import { computerRosterChevronStyle, computerRosterContentStyle } from '../styles/shared'
import { Action } from '../components/Primitives'
import { useRef, type ReactNode } from 'react'
import { Icon } from '../components/Icon'
import { HStack } from '../components/Stack'
import { Text } from '../components/Text'
import { NotificationDot } from '../components/NotificationDot'
import type { Dot } from '@shared/dot'
import { statusGroupTitle, type BotStatusGroup } from '@shared/work'
import { useSlide } from '../lib/slide'
import type { pointerDrag } from '../lib/pointer-drag'
import { useTr } from '../lib/use-language'
import './computer-roster.css'

const rosterLabelStyle = [
  'roster-label tw:w-full tw:mt-2 tw:[padding:5px_8px] tw:text-secondary tw:[border-radius:var(--radius-s)]',
  'tw:text-left',
].join(' ')

interface Props {
  name: string
  count: number
  /** The highest notification dot of its bots' chats, shown while it's folded. */
  dot: Dot | null
  folded: boolean
  toggle: () => void
  /** Its right-click menu; none on the Hidden section. */
  onContext?: (x: number, y: number) => void
  drag?: ReturnType<typeof pointerDrag>
  move?: (offset: number) => void
  children: ReactNode
}

/** A section the user made (Slack's custom sidebar sections), or the Hidden section: its header folds its rows. */
export function RosterSection({ name, count, dot, folded, toggle, onContext, drag, move, children }: Props) {
  const tr = useTr()
  const section = useRef<HTMLElement>(null)
  useSlide(section)
  return (
    <section ref={section} aria-label={name}>
      <Action data-section-heading className="roster-section-toggle tw:w-full tw:mt-2 tw:[padding:5px_8px] tw:text-secondary tw:[border-radius:var(--radius-s)] tw:text-left tw:hover:[background:var(--bubble-agent)]" {...drag} onKeyDown={(e) => {
        if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) { e.preventDefault(); e.stopPropagation(); move?.(e.key === 'ArrowUp' ? -1 : 1) }
      }} aria-expanded={!folded} aria-label={folded && dot === 'needsYou' ? `${name}, ${tr('Needs approval')}` : name} title={name} onClick={toggle}
        onContextMenu={(e) => {
          e.preventDefault()
          onContext?.(e.clientX, e.clientY)
        }}>
        <HStack gap={5}>
          <span className={`${computerRosterChevronStyle} ${folded ? 'collapsed' : ''}`}><Icon name="chevron.down" size={9} /></span>
          <Text size="caption" weight="semibold" truncate grow>{name}</Text>
          <Text size="caption" tone="tertiary" tabular>{count}</Text>
          {folded && dot ? <NotificationDot dot={dot} /> : null}
        </HStack>
      </Action>
      <div className={`${computerRosterContentStyle} ${folded ? 'collapsed' : ''}`} inert={folded} aria-hidden={folded}>
        <div>{children}</div>
      </div>
    </section>
  )
}

/** A Group by status heading over the bots in no section: the group's name and how many bots it has. */
export function StatusLabel({ group, count }: { group: BotStatusGroup; count: number }) {
  const tr = useTr()
  const label = useRef<HTMLDivElement>(null)
  useSlide(label)
  return <div ref={label} className={rosterLabelStyle} role="heading" aria-level={3}>
    <HStack gap={5}>
      <Text as="span" size="caption" weight="semibold" tone="secondary" grow>{tr(statusGroupTitle(group, 'bots'))}</Text>
      <Text as="span" size="caption" tone="tertiary" tabular>{count}</Text>
    </HStack>
  </div>
}

/** The plain "Bots" label over the bots in no section, set like a section's name; it folds nothing. */
export function RosterLabel({ drag, move }: { drag?: ReturnType<typeof pointerDrag>; move?: (offset: number) => void }) {
  const tr = useTr()
  const label = useRef<HTMLButtonElement>(null)
  useSlide(label)
  return <Action ref={label} data-section-heading className={rosterLabelStyle} {...drag} aria-label={tr('Bots')}
    onKeyDown={(e) => {
      if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) { e.preventDefault(); e.stopPropagation(); move?.(e.key === 'ArrowUp' ? -1 : 1) }
    }}>
    <Text as="span" size="caption" weight="semibold" tone="secondary">{tr('Bots')}</Text>
  </Action>
}
