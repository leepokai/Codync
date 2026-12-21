import { Action } from '../../components/Primitives'
import { usedText, windowTitle, type UsageProvider, type UsageWindow } from '@shared/models'
import { prefs, usePref } from '../../lib/prefs'
import { usePixelRatio } from '../../lib/theme'
import { useResetLine, useTr } from '../../lib/use-language'
import { UsageBar } from '../usage/UsageBar'
import { mascotDataURL } from '../usage/ProviderMascot'
import { tightest, tightestLogin } from '../usage/usage-logins'
import { providerTintCSS, resetDescription, windowReading } from '../usage/usage-model'
import type { IslandModel } from './island-model'

// Codync's own part of the island: this computer's plan limits, the login nearest a limit per
// agent, as a meter in the header and a Usage tab.

/** A provider's character for the black island, whatever the system appearance. */
function Mascot({ provider, size }: { provider: UsageProvider; size: number }) {
  const [style] = usePref(prefs.usageIconStyle)
  const ratio = usePixelRatio()
  const src = mascotDataURL(provider, size, style, true, ratio)
  return src ? <img src={src} alt="" width={size} height={size} className="island-mascot tw:flex-none" /> : null
}

/** The limit closest to running out, across providers. */
function tightestOverall(usage: UsageProvider[]): { provider: UsageProvider; window: UsageWindow } | null {
  let best: { provider: UsageProvider; window: UsageWindow } | null = null
  for (const provider of usage) {
    const window = tightest(provider)
    if (window && (!best || window.percent > best.window.percent)) best = { provider, window }
  }
  return best
}

/** Header: the tightest limit as its provider's character, a short bar and the percent; opens Usage. */
export function UsageMeter({ model }: { model: IslandModel }) {
  const tr = useTr()
  const line = useResetLine()
  const top = tightestOverall(model.summary.usage)
  if (!top) return null
  const { provider, window } = top
  const title = tr(windowTitle(window))
  const reset = resetDescription(window)
  const spoken = reset ? line(reset) : ''
  const used = usedText(window.percent, tr)
  return (
    <Action
      className="island-meter tw:h-7.5 tw:py-0 tw:px-1.5 tw:[border-radius:15px] tw:flex tw:items-center tw:gap-1.5 tw:bg-transparent tw:text-secondary tw:[font-size:12px] tw:tabular-nums tw:[transition:background-color_var(--hover),_color_var(--hover)] tw:hover:[background:var(--island-fill)] tw:hover:text-text"
      title={`${provider.name} · ${title} · ${used}${spoken ? ` · ${spoken}` : ''}`}
      aria-label={`${tr('Usage')}: ${provider.name} ${title} ${used}`}
      onClick={() => model.setTab('usage')}
    >
      <Mascot provider={provider} size={15} />
      <span className="island-meter-bar tw:w-7 tw:flex">
        <UsageBar percent={window.percent} tint={providerTintCSS(provider.id)} />
      </span>
      <span className="island-meter-value">{`${Math.round(window.percent)}%`}</span>
    </Action>
  )
}

/**
 * The two providers closest to a limit side by side, each window a bar with when it resets. The
 * header meter's provider is always one of them; ones with notes only come last.
 */
export function UsageView({ model }: { model: IslandModel }) {
  const usage = [...model.summary.usage].sort((a, b) => (tightest(b)?.percent ?? -1) - (tightest(a)?.percent ?? -1))
  const tr = useTr()
  const line = useResetLine()
  if (!usage.length) {
    return (
      <div className="island-card tw:relative tw:h-full tw:box-border tw:[border-radius:20px] tw:[background:var(--island-card)] tw:overflow-hidden tw:text-text island-empty tw:flex tw:items-center tw:gap-7 tw:[padding:0_22px_0_29px] tw:[&_.island-title]:[font-size:16px]">
        <span className="island-empty-text tw:flex-1 tw:min-w-0 tw:flex tw:flex-col tw:[gap:5px]">
          <span className="island-title tw:[font-size:17px] tw:font-bold">{tr('No usage yet.')}</span>
          <span className="island-subtitle tw:[font-size:13px] tw:[line-height:1.35] tw:text-secondary">{tr('Plan limits show up here once an agent reports them.')}</span>
        </span>
      </div>
    )
  }
  return (
    <div className="island-row-cards tw:flex tw:h-full tw:gap-2.5">
      {usage.slice(0, 2).map((provider) => (
        <div key={provider.id} className="island-card tw:relative tw:h-full tw:box-border tw:[border-radius:20px] tw:[background:var(--island-card)] tw:overflow-hidden tw:text-text island-usage tw:flex-1 tw:min-w-0 tw:flex tw:flex-col tw:justify-center tw:gap-2 tw:py-0 tw:px-4.5">
          <div className="island-agent tw:flex tw:items-center tw:[gap:7px] tw:min-w-0 tw:h-6.5">
            <Mascot provider={provider} size={20} />
            <span className="island-agent-name tw:[font-size:14px] tw:font-semibold tw:whitespace-nowrap">{provider.name}</span>
          </div>
          {tightestLogin(provider).windows.slice(0, 3).map((w) => (
            <div key={w.id} className="island-usage-row tw:flex tw:items-center tw:gap-2.5 tw:[font-size:12px] tw:whitespace-nowrap">
              <span className="island-usage-title tw:w-14 tw:flex-none tw:overflow-hidden tw:text-ellipsis">{tr(windowTitle(w))}</span>
              {w.text ? (
                <span className="island-usage-note tw:flex-1 tw:min-w-0 tw:overflow-hidden tw:text-ellipsis tw:text-right">{w.text}</span>
              ) : (
                <>
                  <UsageBar percent={w.percent} tint={providerTintCSS(provider.id)} />
                  <span className="island-usage-value tw:min-w-16 tw:flex-none tw:text-right tw:tabular-nums">{windowReading(w, tr)}</span>
                  <span className="island-usage-reset tw:w-19 tw:flex-none tw:text-right tw:text-secondary tw:overflow-hidden tw:text-ellipsis">{line(resetDescription(w) ?? '')}</span>
                </>
              )}
            </div>
          ))}
        </div>
      ))}
    </div>
  )
}
