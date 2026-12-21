import { Action } from '../components/Primitives'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { IconButton, Spinner } from '../components/Controls'
import { Icon } from '../components/Icon'
import { NotificationDot } from '../components/NotificationDot'
import type { Dot } from '@shared/dot'
import type { pointerDrag } from '../lib/pointer-drag'
import { useTr } from '../lib/use-language'
import { fill } from '@shared/fill'
import { useSlide } from '../lib/slide'
import type { BotStore } from '../store/bot-store'
import { ComputerBadge } from './ComputerBadge'
import './computer-roster.css'

interface Props {
  store: BotStore
  collapsed: boolean
  /** The highest notification dot of its bots' chats, shown while it's folded. */
  dot: Dot | null
  previous?: string
  next?: string
  /** Its heading's copy is under the pointer: the section keeps its slot empty. */
  lifted: boolean
  drag: ReturnType<typeof pointerDrag>
  toggle: () => void
  move: (id: string, target: string) => void
  /** This computer's own Extensions; absent while it can't be reached. */
  openExtensions?: () => void
  /** Its screen, for another computer that has one; absent otherwise. */
  openScreen?: () => void
  /** This computer's workflows, beside Extensions. */
  openWorkflows?: () => void
  /** Reconnect now, while it reads Offline (`computerReconnect`). */
  reconnect?: () => void
  /** An attempt to reach it is under way. */
  connecting: boolean
  children: ReactNode
}

export function ComputerRosterSection({ store, collapsed, dot, previous, next, lifted, drag, toggle, move, openExtensions, openScreen, openWorkflows, reconnect, connecting, children }: Props) {
  const tr = useTr()
  const section = useRef<HTMLElement>(null)
  const id = store.computer.id
  useSlide(section)
  return (
    <section ref={section} className={`computer-roster-section tw:flex-none tw:min-w-0 tw:[transition:opacity_var(--layout)] tw:[&.lifted]:opacity-0 ${lifted ? 'lifted' : ''}`} aria-label={store.hostName} data-computer-section={id}>
      <div className="computer-roster-heading tw:flex tw:items-center tw:gap-0.5 tw:[padding:12px_2px_4px]">
        <Action className="computer-roster-toggle tw:flex tw:items-center tw:[gap:5px] tw:flex-1 tw:min-w-0 tw:[padding:5px_4px] tw:text-secondary tw:[border-radius:var(--radius-s)] tw:cursor-grab tw:hover:[background:var(--bubble-agent)]" aria-expanded={!collapsed} data-computer-heading={id}
          aria-label={`${store.hostName}, ${store.connectionLabel}`} title={fill(tr('{name} · {other}. Drag to reorder.'), { name: store.hostName, other: store.connectionLabel })}
          onClick={toggle}
          {...drag}
          onKeyDown={(event) => {
            if (!event.altKey || !['ArrowUp', 'ArrowDown'].includes(event.key)) return
            event.preventDefault()
            event.stopPropagation()
            const target = event.key === 'ArrowUp' ? previous : next
            if (target) move(id, target)
          }}>
          <ComputerHeadingLabel store={store} collapsed={collapsed} dot={collapsed ? dot : null} />
        </Action>
        <ReconnectAction reconnect={reconnect} connecting={connecting} />
        {openScreen ? <IconButton className="computer-roster-action tw:flex-none" title="Screen" icon="display" size={24} onClick={openScreen} /> : null}
        {openWorkflows ? <IconButton className="computer-roster-action tw:flex-none" title="Workflows" icon="flowchart" size={24} onClick={openWorkflows} /> : null}
        {openExtensions ? <IconButton className="computer-roster-action tw:flex-none" title="Extensions" icon="square.grid.2x2" size={24} onClick={openExtensions} /> : null}
      </div>
      <div className={`computer-roster-content tw:grid tw:[grid-template-rows:1fr] tw:opacity-100 tw:[transition:grid-template-rows_var(--layout),_opacity_var(--layout)] tw:[&.collapsed]:[grid-template-rows:0fr] tw:[&.collapsed]:opacity-0 tw:[&_>_div]:min-h-0 tw:[&_>_div]:overflow-hidden ${collapsed ? 'collapsed' : ''}`} inert={collapsed} aria-hidden={collapsed}>
        <div>{children}</div>
      </div>
    </section>
  )
}

/** A heading's badge, name, connection, its folded bots' dot and fold chevron; also its lifted copy while dragged. */
export function ComputerHeadingLabel({ store, collapsed, dot = null }: { store: BotStore; collapsed: boolean; dot?: Dot | null }) {
  const tr = useTr()
  return (
    <>
      <ComputerBadge computer={store.computer} size={20} />
      <span className="computer-roster-label tw:flex tw:flex-1 tw:min-w-0 tw:items-baseline tw:gap-1.5 tw:[font-size:var(--text-caption)] tw:text-left tw:[&_strong]:overflow-hidden tw:[&_strong]:text-ellipsis tw:[&_strong]:whitespace-nowrap tw:[&_>_span]:text-tertiary tw:[&_>_span]:[font-size:var(--text-caption)] tw:[&_>_span]:whitespace-nowrap tw:[&_>_.computer-roster-status]:ml-auto tw:[&_>_.warning]:[color:var(--attention)]">
        <strong>{store.hostName}</strong>
        <span className={`computer-roster-status ${store.isUnreachable ? 'warning' : ''}`}>{tr(store.connectionLabel)}</span>
      </span>
      {dot ? <NotificationDot dot={dot} /> : null}
      <span className={`computer-roster-chevron tw:flex-none tw:flex tw:[transition:transform_var(--layout)] tw:[&.collapsed]:[transform:rotate(-90deg)] ${collapsed ? 'collapsed' : ''}`}><Icon name="chevron.down" size={9} /></span>
    </>
  )
}

/** Offline: a Reconnect button; once pressed, a spinner while that attempt runs, then the button again if it failed. */
function ReconnectAction({ reconnect, connecting }: { reconnect?: () => void; connecting: boolean }) {
  const tr = useTr()
  const [asked, setAsked] = useState(false)
  // The attempt it asked for ended (online, or offline again).
  useEffect(() => { if (!connecting) setAsked(false) }, [connecting])
  if (asked && connecting) return <span className="computer-roster-action tw:flex-none computer-roster-reconnecting tw:inline-flex tw:items-center tw:justify-center tw:w-6 tw:h-6" role="status" aria-label={tr('Reconnecting…')}><Spinner /></span>
  if (!reconnect) return null
  return <IconButton className="computer-roster-action tw:flex-none" title="Reconnect" icon="arrow.clockwise" size={24} onClick={() => { setAsked(true); reconnect() }} />
}
