import { useRef } from 'react'
import { contentTop, isOpenMode, type IslandBot, type IslandMode, type IslandNotice, type IslandTab } from '@shared/island'
import { Icon } from '../../components/Icon'
import { usePresence } from '../../components/Overlay'
import { useModel } from '../../lib/observable'
import { PINNED_LEAVE_MS, type IslandModel } from './island-model'
import { useCrossFade } from './island-motion'
import { Approval, Empty, Message, Notice, Overview, Wings } from './IslandViews'
import { UsageMeter, UsageView } from './IslandUsage'
import { useTr } from '../../lib/use-language'
import './island.css'
import './island-views.css'

/** How long the views stay on screen while the shape folds back into the notch (its 0.34 s close). */
const FOLD_MS = 340

/** The notch island: a black shape that grows out of the notch and folds back into it. */
export function IslandWindow({ model }: { model: IslandModel }) {
  const tr = useTr()
  useModel(model)
  const { mode, frame } = model
  const open = isOpenMode(mode)
  const winged = mode === 'compact' || mode === 'peek'
  const closed = winged || mode === 'hidden'
  // What was on screen stays (fading) while the shape shrinks, so folding away is animated too.
  const lastOpen = useRef<IslandMode>(mode)
  const lastWings = useRef<IslandMode>(mode)
  if (open) lastOpen.current = mode
  if (winged) lastWings.current = mode
  const views = usePresence(open, FOLD_MS, false)
  const wings = usePresence(winged, FOLD_MS, false)
  return (
    <div
      className={`island ${model.growing ? 'growing' : 'shrinking'} ${model.screen.notch ? '' : 'edge'}`}
      data-mode={mode}
      style={{ width: frame.width, height: frame.height }}
      role={closed ? 'button' : undefined}
      aria-label={closed ? tr('Show bots') : undefined}
      onClick={closed ? () => model.openNow() : undefined}
    >
      <span className="island-ear left" />
      <span className="island-ear right" />
      <div className="island-body" style={{ borderBottomLeftRadius: frame.radius, borderBottomRightRadius: frame.radius }}>
        {wings.mounted ? (
          <div className={`island-layer ${wings.shown ? '' : 'leaving'}`}>
            <Wings model={model} peek={lastWings.current === 'peek'} />
          </div>
        ) : null}
        {views.mounted ? (
          <div className={`island-layer island-views ${views.shown ? '' : 'leaving'}`}>
            <OpenViews model={model} mode={lastOpen.current} />
          </div>
        ) : null}
        {open && model.closing ? <span className="island-countdown" style={{ animationDuration: `${PINNED_LEAVE_MS}ms` }} /> : null}
      </div>
    </div>
  )
}

/** How long the view a tab switch replaced takes to fade while the next one fades in. */
const SWITCH_MS = 220

/**
 * The header and the view under it. Switching tabs (or an alert taking over) only cross-fades
 * the view: the shape keeps its size.
 */
function OpenViews({ model, mode }: { model: IslandModel; mode: IslandMode }) {
  const previous = useCrossFade(mode, SWITCH_MS)
  return (
    <>
      <Header model={model} mode={mode} />
      {(previous ? [previous, mode] : [mode]).map((m) => (
        <div key={m} className={`island-content ${m === previous ? 'leaving' : ''}`} style={{ top: contentTop(model.screen) }}>
          <View model={model} mode={m} leaving={m === previous} />
        </div>
      ))}
    </>
  )
}

function View({ model, mode, leaving }: { model: IslandModel; mode: IslandMode; leaving: boolean }) {
  switch (mode) {
    case 'overview':
      return <Overview model={model} />
    case 'empty':
      return <Empty model={model} />
    case 'approval':
      return model.permission ? <Approval model={model} card={model.permission} /> : null
    case 'finished':
    case 'failed':
      return <NoticeView model={model} leaving={leaving} />
    case 'message':
      return <Message model={model} />
    case 'usage':
      return <UsageView model={model} />
    default:
      return null
  }
}

function NoticeView({ model, leaving }: { model: IslandModel; leaving: boolean }) {
  const shown = useRef<{ bot: IslandBot; notice: IslandNotice } | null>(null)
  if (!leaving) {
    const { notice, noticeBot: bot } = model
    shown.current = notice && bot ? { bot, notice } : null
  }
  return shown.current ? <Notice model={model} bot={shown.current.bot} notice={shown.current.notice} /> : null
}

const TABS: { tab: IslandTab; icon: string; label: string }[] = [
  { tab: 'bots', icon: 'house.fill', label: 'Bots' },
  { tab: 'message', icon: 'bubble.left.fill', label: 'Message a bot' },
  { tab: 'usage', icon: 'gauge.with.dots.needle.33percent', label: 'Usage' },
]

/** Tabs on the left of the notch; the working count, the usage meter and Codync on the right. */
function Header({ model, mode }: { model: IslandModel; mode: IslandMode }) {
  const tr = useTr()
  const selected = mode === 'message' || mode === 'usage' ? mode : mode === 'overview' || mode === 'empty' ? 'bots' : null
  const count = model.activeCount
  return (
    <div className="island-header">
      <div className="island-tabs">
        {TABS.map((t) => (
          <button key={t.tab} className={`island-tab ${selected === t.tab ? 'selected' : ''}`} title={t.label} aria-label={t.label} onClick={() => model.setTab(t.tab)}>
            <Icon name={t.icon} size={13} scaled={false} />
          </button>
        ))}
        <button className="island-tab" title={tr('New bot')} aria-label={tr('New bot')} onClick={() => model.newBot()}>
          <Icon name="plus" size={13} weight="semibold" scaled={false} />
        </button>
      </div>
      <div className="island-tabs">
        {count ? <span className="island-count">{tr('{count} working').replaceAll('{count}', () => String(count))}</span> : null}
        <UsageMeter model={model} />
        <button className="island-tab" title={tr('Open Codync')} aria-label={tr('Open Codync')} onClick={() => model.openApp()}>
          <Icon name="arrow.up.right.square" size={13} scaled={false} />
        </button>
      </div>
    </div>
  )
}
