import { Action } from '../../components/Primitives'
import { useRef } from 'react'
import { contentTop, isOpenMode, type IslandMode, type IslandTab } from '@shared/island'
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
      className={`island tw:[&_.styled-button]:h-8 tw:[&_.styled-button]:[border-radius:16px] tw:[&_.styled-button]:py-0 tw:[&_.styled-button]:px-3.5 tw:[&_.styled-button]:[font-size:13px] tw:[&_.styled-button]:font-medium tw:[&_.styled-button]:gap-2 tw:absolute tw:top-0 tw:[left:50%] tw:[transform:translateX(-50%)] tw:text-text tw:[font-size:13px] tw:[transition:width_0.52s_var(--island-spring),_height_0.52s_var(--island-spring),_opacity_0.2s_var(--ease)] tw:[&.shrinking]:[transition:width_0.34s_var(--island-fold),_height_0.34s_var(--island-fold),_opacity_0.2s_var(--ease)] tw:[&.edge_.island-ear]:w-2.5 tw:[&.edge_.island-ear]:h-2.5 tw:[&.edge_.island-ear.left]:[left:-10px] tw:[&.edge_.island-ear.left]:[background:radial-gradient(circle_at_0_100%,_transparent_9.5px,_var(--island-shape)_10px)] tw:[&.edge_.island-ear.right]:[right:-10px] tw:[&.edge_.island-ear.right]:[background:radial-gradient(circle_at_100%_100%,_transparent_9.5px,_var(--island-shape)_10px)] tw:motion-reduce:[transition:none] tw:motion-reduce:[&.shrinking]:[transition:none] ${model.growing ? 'growing' : 'shrinking'} ${model.screen.notch ? '' : 'edge'}`}
      data-mode={mode}
      style={{ width: frame.width, height: frame.height }}
    >
      {closed ? <Action className="tw:absolute tw:inset-0 tw:z-10" aria-label={tr('Show bots')} onClick={() => model.openNow()} /> : null}
      <span className="island-ear tw:absolute tw:top-0 tw:w-3.5 tw:h-3.5 tw:[&.left]:[left:-14px] tw:[&.left]:[background:radial-gradient(circle_at_0_100%,_transparent_13.5px,_var(--island-shape)_14px)] tw:[&.right]:[right:-14px] tw:[&.right]:[background:radial-gradient(circle_at_100%_100%,_transparent_13.5px,_var(--island-shape)_14px)] left" />
      <span className="island-ear tw:absolute tw:top-0 tw:w-3.5 tw:h-3.5 tw:[&.left]:[left:-14px] tw:[&.left]:[background:radial-gradient(circle_at_0_100%,_transparent_13.5px,_var(--island-shape)_14px)] tw:[&.right]:[right:-14px] tw:[&.right]:[background:radial-gradient(circle_at_100%_100%,_transparent_13.5px,_var(--island-shape)_14px)] right" />
      <div className="island-body tw:absolute tw:inset-0 tw:overflow-hidden tw:[background:var(--island-shape)] tw:[transition:border-radius_0.34s_var(--ease)] tw:motion-reduce:[transition:none]" style={{ borderBottomLeftRadius: frame.radius, borderBottomRightRadius: frame.radius }}>
        {wings.mounted ? (
          <div className={`island-layer tw:absolute tw:inset-0 tw:[&.leaving]:opacity-0 tw:[&.leaving]:[transform:scale(0.97)] tw:[&.leaving]:[transition:opacity_0.16s_var(--ease),_filter_0.16s_var(--ease),_transform_0.16s_var(--ease)] tw:[&.leaving]:pointer-events-none tw:motion-reduce:[&.leaving]:[transition:none] ${wings.shown ? '' : 'leaving'}`}>
            <Wings model={model} peek={lastWings.current === 'peek'} />
          </div>
        ) : null}
        {views.mounted ? (
          <div className={`island-layer tw:absolute tw:inset-0 tw:[&.leaving]:opacity-0 tw:[&.leaving]:[transform:scale(0.97)] tw:[&.leaving]:[transition:opacity_0.16s_var(--ease),_filter_0.16s_var(--ease),_transform_0.16s_var(--ease)] tw:[&.leaving]:pointer-events-none tw:motion-reduce:[&.leaving]:[transition:none] island-views ${views.shown ? '' : 'leaving'}`}>
            <OpenViews model={model} mode={lastOpen.current} />
          </div>
        ) : null}
        {open && model.closing ? <span className="island-countdown tw:absolute tw:bottom-1 tw:[left:50%] tw:[transform:translateX(-50%)] tw:h-0.5 tw:[border-radius:1px] tw:[background:rgba(var(--text-rgb),_0.35)]" style={{ animationDuration: `${PINNED_LEAVE_MS}ms` }} /> : null}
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
        <div key={m} className={`island-content tw:absolute tw:left-2.5 tw:right-2.5 tw:bottom-2.5 tw:[&.leaving]:opacity-0 tw:[&.leaving]:[transition:opacity_0.14s_var(--ease),_filter_0.14s_var(--ease)] tw:[&.leaving]:pointer-events-none tw:motion-reduce:[&.leaving]:[transition:none] ${m === previous ? 'leaving' : ''}`} style={{ top: contentTop(model.screen) }}>
          <View model={model} mode={m} />
        </div>
      ))}
    </>
  )
}

function View({ model, mode }: { model: IslandModel; mode: IslandMode }) {
  switch (mode) {
    case 'overview':
      return <Overview model={model} />
    case 'empty':
      return <Empty model={model} />
    case 'approval':
      return model.permission ? <Approval model={model} card={model.permission} /> : null
    case 'finished':
    case 'failed':
      return model.noticeBot ? <Notice model={model} bot={model.noticeBot} failed={mode === 'failed'} /> : null
    case 'message':
      return <Message model={model} />
    case 'usage':
      return <UsageView model={model} />
    default:
      return null
  }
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
    <div className="island-header tw:absolute tw:top-0.5 tw:left-3.5 tw:right-3.5 tw:h-8 tw:flex tw:items-center tw:justify-between">
      <div className="island-tabs tw:flex tw:items-center tw:gap-1.5">
        {TABS.map((t) => (
          <Action key={t.tab} className={`island-tab tw:w-7.5 tw:h-7.5 tw:[border-radius:15px] tw:grid tw:[place-items:center] tw:bg-transparent tw:text-secondary tw:[transition:background-color_var(--hover),_color_var(--hover)] tw:hover:[background:var(--island-fill)] tw:hover:text-text tw:[&.selected]:[background:var(--bubble-agent)] tw:[&.selected]:text-text ${selected === t.tab ? 'selected' : ''}`} title={t.label} aria-label={t.label} onClick={() => model.setTab(t.tab)}>
            <Icon name={t.icon} size={13} scaled={false} />
          </Action>
        ))}
        <Action className="island-tab tw:w-7.5 tw:h-7.5 tw:[border-radius:15px] tw:grid tw:[place-items:center] tw:bg-transparent tw:text-secondary tw:[transition:background-color_var(--hover),_color_var(--hover)] tw:hover:[background:var(--island-fill)] tw:hover:text-text tw:[&.selected]:[background:var(--bubble-agent)] tw:[&.selected]:text-text" title={tr('New bot')} aria-label={tr('New bot')} onClick={() => model.newBot()}>
          <Icon name="plus" size={13} weight="semibold" scaled={false} />
        </Action>
      </div>
      <div className="island-tabs tw:flex tw:items-center tw:gap-1.5">
        {count ? <span className="island-count tw:[font-size:12px] tw:text-secondary tw:mr-1">{tr('{count} working').replaceAll('{count}', () => String(count))}</span> : null}
        <UsageMeter model={model} />
        <Action className="island-tab tw:w-7.5 tw:h-7.5 tw:[border-radius:15px] tw:grid tw:[place-items:center] tw:bg-transparent tw:text-secondary tw:[transition:background-color_var(--hover),_color_var(--hover)] tw:hover:[background:var(--island-fill)] tw:hover:text-text tw:[&.selected]:[background:var(--bubble-agent)] tw:[&.selected]:text-text" title={tr('Open Codync')} aria-label={tr('Open Codync')} onClick={() => model.openApp()}>
          <Icon name="arrow.up.right.square" size={13} scaled={false} />
        </Action>
      </div>
    </div>
  )
}
