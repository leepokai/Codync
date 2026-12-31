import { Action } from '../components/Primitives'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { IconButton, Spinner } from '../components/Controls'
import { Icon } from '../components/Icon'
import { NotificationDot } from '../components/NotificationDot'
import { Text } from '../components/Text'
import type { Dot } from '@shared/dot'
import type { pointerDrag } from '../lib/pointer-drag'
import { useTr } from '../lib/use-language'
import { fill } from '@shared/fill'
import { useSlide } from '../lib/slide'
import type { BotStore } from '../store/bot-store'
import { ComputerBadge } from './ComputerBadge'
import { reachable } from './workflows/pins'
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
  /** This computer's own Marketplace; absent while it can't be reached. */
  openMarketplace?: () => void
  /** Its screen, for another computer that has one; absent otherwise. */
  openScreen?: () => void
  /** This computer's workflows, beside Marketplace. */
  openWorkflows?: () => void
  /** Reconnect now, while it reads Offline (`computerReconnect`). */
  reconnect?: () => void
  /** An attempt to reach it is under way. */
  connecting: boolean
  children: ReactNode
}

export function ComputerRosterSection({ store, collapsed, dot, previous, next, lifted, drag, toggle, move, openMarketplace, openScreen, openWorkflows, reconnect, connecting, children }: Props) {
  const tr = useTr()
  const section = useRef<HTMLElement>(null)
  const id = store.computer.id
  useSlide(section)
  return (
    <section ref={section} className={`computer-roster-section ${lifted ? 'lifted' : ''}`} aria-label={store.hostName} data-computer-section={id}>
      <div className="computer-roster-heading">
        <Action className="computer-roster-toggle" aria-expanded={!collapsed} data-computer-heading={id}
          aria-label={`${store.hostName}, ${tr(store.connectionLabel)}`} title={fill(tr('{name} · {other}. Drag to reorder.'), { name: store.hostName, other: tr(store.connectionLabel) })}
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
        {openScreen ? <IconButton className="computer-roster-action" title="Screen" icon="display" size={24} onClick={openScreen} /> : null}
        {openWorkflows ? <IconButton className="computer-roster-action" title="Workflows" icon="flowchart" size={24} onClick={openWorkflows} /> : null}
        {openMarketplace ? <IconButton className="computer-roster-action" title="Marketplace" icon="puzzlepiece.extension" size={24} onClick={openMarketplace} /> : null}
      </div>
      <div className={`computer-roster-content ${collapsed ? 'collapsed' : ''}`} inert={collapsed} aria-hidden={collapsed}>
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
      <span className={`computer-roster-label${reachable(store) ? ' well' : ''}`}>
        <strong className="truncate">{store.hostName}</strong>
        <Text size="caption" tone={store.isUnreachable ? 'attention' : 'tertiary'}>{tr(store.connectionLabel)}</Text>
      </span>
      {dot ? <NotificationDot dot={dot} /> : null}
      <span className={`computer-roster-chevron ${collapsed ? 'collapsed' : ''}`}><Icon name="chevron.down" size={9} /></span>
    </>
  )
}

/** Offline: a Reconnect button; once pressed, a spinner while that attempt runs, then the button again if it failed. */
function ReconnectAction({ reconnect, connecting }: { reconnect?: () => void; connecting: boolean }) {
  const tr = useTr()
  const [asked, setAsked] = useState(false)
  // The attempt it asked for ended (online, or offline again).
  useEffect(() => { if (!connecting) setAsked(false) }, [connecting])
  if (asked && connecting) return <span className="computer-roster-action computer-roster-reconnecting" role="status" aria-label={tr('Reconnecting…')}><Spinner /></span>
  if (!reconnect) return null
  return <IconButton className="computer-roster-action" title="Reconnect" icon="arrow.clockwise" size={24} onClick={() => { setAsked(true); reconnect() }} />
}
