import { Action } from '../../components/Primitives'
import { useRef } from 'react'
import type { IslandBot } from '@shared/island'
import { CharacterAvatar, type Mood } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { useTr } from '../../lib/use-language'
import { fill } from '@shared/fill'
import { useArrivals, useFlip } from './island-motion'
import { avatarColor, palette, withAlpha } from '../../lib/theme'

// Pieces the island's views share: the big character with its glow and
// badge, the agent row, the column of other bots and the key hint on a button.

export type Badge = 'working' | 'needsYou' | 'finished' | 'failed' | null

/** State colors: amber needs you, green done, red failed (Codync's palette has no others). */
export const AMBER = palette(true).warning
export const GREEN = '#34D399'
export const RED = '#F4505E'

export const moodOf = (bot: Pick<IslandBot, 'status'>): Mood =>
  bot.status === 'needsYou' ? 'needsYou' : bot.status === 'working' ? 'working' : 'idle'

export const badgeOf = (bot: Pick<IslandBot, 'status'>): Badge =>
  bot.status === 'needsYou' ? 'needsYou' : bot.status === 'working' ? 'working' : bot.status === 'failed' ? 'failed' : null

function glowOf(badge: Badge, color: string) {
  switch (badge) {
    case 'needsYou':
      return AMBER
    case 'finished':
      return GREEN
    case 'failed':
      return RED
    case 'working':
      return avatarColor(color)
    case null:
      return null
  }
}

/** The bot in the big slot: its character, a glow in its state's color and a badge. */
export function BigCharacter({ bot, size, mood, badge, onOpen }: {
  bot: Pick<IslandBot, 'shape' | 'color' | 'customIcon'>
  size: number
  mood: Mood
  badge: Badge
  onOpen?: () => void
}) {
  const tr = useTr()
  const glow = glowOf(badge, bot.color)
  const inner = (
    <>
      {glow ? <span aria-hidden className="island-glow tw:absolute tw:[inset:-18px] tw:rounded-full" style={{ background: `radial-gradient(circle, ${withAlpha(glow, 0.36)}, ${withAlpha(glow, 0)} 68%)` }} /> : null}
      <CharacterAvatar customIcon={bot.customIcon} shape={bot.shape} color={bot.color} size={size} mood={mood} dark />
      <StateBadge badge={badge} />
    </>
  )
  const style = { width: size, height: size }
  return onOpen ? (
    <Action className="island-big tw:relative tw:flex-none tw:[background:none] tw:[&_canvas]:relative" style={style} onClick={onOpen} title={tr('Open conversation')} aria-label={tr('Open conversation')}>
      {inner}
    </Action>
  ) : (
    <span className="island-big tw:relative tw:flex-none tw:[background:none] tw:[&_canvas]:relative" style={style}>
      {inner}
    </span>
  )
}

export function StateBadge({ badge, small = false }: { badge: Badge; small?: boolean }) {
  const tr = useTr()
  if (!badge) return null
  if (badge === 'working' && !small) {
    return (
      <span className="island-badge tw:absolute tw:[left:-5px] tw:[top:3px] tw:z-1 tw:w-4.5 tw:h-4.5 tw:rounded-full tw:[box-shadow:0_0_0_2.5px_var(--island-shape)] tw:grid tw:[place-items:center] tw:text-on-accent tw:[&.orb]:[left:-7px] tw:[&.orb]:[top:1px] tw:[&.orb]:w-5.5 tw:[&.orb]:h-5.5 tw:[&.orb]:[background:var(--island-shape)] tw:[&.orb]:[box-shadow:0_0_0_1.5px_rgba(var(--text-rgb),_0.14)] tw:[&.dots]:[left:-6px] tw:[&.dots]:top-1 tw:[&.dots]:w-auto tw:[&.dots]:h-4 tw:[&.dots]:py-0 tw:[&.dots]:px-1 tw:[&.dots]:[border-radius:8px] tw:[&.dots]:bg-text tw:[&.dots]:flex tw:[&.dots]:items-center tw:[&.dots]:gap-0.5 tw:[&.dots_i]:[width:3px] tw:[&.dots_i]:[height:3px] tw:[&.dots_i]:rounded-full tw:[&.dots_i]:bg-on-accent tw:[&.small]:[left:-4px] tw:[&.small]:[top:-3px] tw:[&.small]:[width:9px] tw:[&.small]:[height:9px] tw:[&.small]:[box-shadow:0_0_0_1.5px_var(--island-shape)] tw:[&.dots.small]:w-auto tw:[&.dots.small]:[height:7px] tw:[&.dots.small]:py-0 tw:[&.dots.small]:px-0.5 tw:[&.dots.small]:[gap:1px] tw:[&.dots.small_i]:[width:1.5px] tw:[&.dots.small_i]:[height:1.5px] orb" aria-label={tr('Working')}>
        <ThinkingOrb size={14} color="#F5F6F8" />
      </span>
    )
  }
  if (badge === 'working') {
    return (
      <span className={`island-badge tw:absolute tw:[left:-5px] tw:[top:3px] tw:z-1 tw:w-4.5 tw:h-4.5 tw:rounded-full tw:[box-shadow:0_0_0_2.5px_var(--island-shape)] tw:grid tw:[place-items:center] tw:text-on-accent tw:[&.orb]:[left:-7px] tw:[&.orb]:[top:1px] tw:[&.orb]:w-5.5 tw:[&.orb]:h-5.5 tw:[&.orb]:[background:var(--island-shape)] tw:[&.orb]:[box-shadow:0_0_0_1.5px_rgba(var(--text-rgb),_0.14)] tw:[&.dots]:[left:-6px] tw:[&.dots]:top-1 tw:[&.dots]:w-auto tw:[&.dots]:h-4 tw:[&.dots]:py-0 tw:[&.dots]:px-1 tw:[&.dots]:[border-radius:8px] tw:[&.dots]:bg-text tw:[&.dots]:flex tw:[&.dots]:items-center tw:[&.dots]:gap-0.5 tw:[&.dots_i]:[width:3px] tw:[&.dots_i]:[height:3px] tw:[&.dots_i]:rounded-full tw:[&.dots_i]:bg-on-accent tw:[&.small]:[left:-4px] tw:[&.small]:[top:-3px] tw:[&.small]:[width:9px] tw:[&.small]:[height:9px] tw:[&.small]:[box-shadow:0_0_0_1.5px_var(--island-shape)] tw:[&.dots.small]:w-auto tw:[&.dots.small]:[height:7px] tw:[&.dots.small]:py-0 tw:[&.dots.small]:px-0.5 tw:[&.dots.small]:[gap:1px] tw:[&.dots.small_i]:[width:1.5px] tw:[&.dots.small_i]:[height:1.5px] dots ${small ? 'small' : ''}`} aria-label={tr('Working')}>
        <i />
        <i />
        <i />
      </span>
    )
  }
  const color = badge === 'needsYou' ? AMBER : badge === 'finished' ? GREEN : RED
  const label = badge === 'needsYou' ? 'Needs you' : badge === 'finished' ? 'Done' : 'Failed'
  return (
    <span className={`island-badge tw:absolute tw:[left:-5px] tw:[top:3px] tw:z-1 tw:w-4.5 tw:h-4.5 tw:rounded-full tw:[box-shadow:0_0_0_2.5px_var(--island-shape)] tw:grid tw:[place-items:center] tw:text-on-accent tw:[&.orb]:[left:-7px] tw:[&.orb]:[top:1px] tw:[&.orb]:w-5.5 tw:[&.orb]:h-5.5 tw:[&.orb]:[background:var(--island-shape)] tw:[&.orb]:[box-shadow:0_0_0_1.5px_rgba(var(--text-rgb),_0.14)] tw:[&.dots]:[left:-6px] tw:[&.dots]:top-1 tw:[&.dots]:w-auto tw:[&.dots]:h-4 tw:[&.dots]:py-0 tw:[&.dots]:px-1 tw:[&.dots]:[border-radius:8px] tw:[&.dots]:bg-text tw:[&.dots]:flex tw:[&.dots]:items-center tw:[&.dots]:gap-0.5 tw:[&.dots_i]:[width:3px] tw:[&.dots_i]:[height:3px] tw:[&.dots_i]:rounded-full tw:[&.dots_i]:bg-on-accent tw:[&.small]:[left:-4px] tw:[&.small]:[top:-3px] tw:[&.small]:[width:9px] tw:[&.small]:[height:9px] tw:[&.small]:[box-shadow:0_0_0_1.5px_var(--island-shape)] tw:[&.dots.small]:w-auto tw:[&.dots.small]:[height:7px] tw:[&.dots.small]:py-0 tw:[&.dots.small]:px-0.5 tw:[&.dots.small]:[gap:1px] tw:[&.dots.small_i]:[width:1.5px] tw:[&.dots.small_i]:[height:1.5px] ${small ? 'small' : ''}`} style={{ background: color }} aria-label={label}>
      <Icon name={badge === 'finished' ? 'checkmark' : 'exclamationmark'} size={small ? 5 : 8} weight="black" scaled={false} />
    </span>
  )
}

/** The bot's color dot, its name and what it's doing. */
export function AgentRow({ color, name, subtitle }: { color: string; name: string; subtitle: string }) {
  return (
    <div className="island-agent tw:flex tw:items-center tw:[gap:7px] tw:min-w-0 tw:h-6.5">
      <span className="island-dot tw:w-2 tw:h-2 tw:rounded-full tw:flex-none tw:[&.needs-you]:[background:var(--warning)]" style={{ background: avatarColor(color) }} />
      <span className="island-agent-name tw:[font-size:14px] tw:font-semibold tw:whitespace-nowrap">{name}</span>
      <span className="island-agent-subtitle tw:[font-size:13px] tw:text-secondary tw:whitespace-nowrap tw:overflow-hidden tw:text-ellipsis tw:min-w-0">{subtitle}</span>
    </div>
  )
}

/** The other bots down the right edge; each opens its conversation. */
export function MiniColumn({ bots, onOpen }: { bots: IslandBot[]; onOpen: (ref: string) => void }) {
  const tr = useTr()
  const arrivals = useArrivals(bots.map((b) => b.ref))
  const column = useRef<HTMLDivElement>(null)
  useFlip(column)
  return (
    <div ref={column} className="island-minis tw:w-10.5 tw:flex tw:flex-col tw:items-center tw:gap-1.5 tw:pt-1">
      {bots.map((b) => (
        <Action key={b.ref} data-flip={b.ref} className={`island-mini tw:relative tw:flex-none tw:[background:none] ${arrivals.has(b.ref) ? 'island-swap' : ''}`} title={b.name} aria-label={fill(tr('Open {name}'), { name: b.name })} onClick={() => onOpen(b.ref)}>
          <CharacterAvatar customIcon={b.customIcon} shape={b.shape} color={b.color} size={18} mood={moodOf(b)} dark />
          <StatusDot bot={b} />
        </Action>
      ))}
    </div>
  )
}

/** A small dot on a mini character: amber needs you, white working, red failed. */
export function StatusDot({ bot }: { bot: Pick<IslandBot, 'status'> }) {
  const color = bot.status === 'needsYou' ? AMBER : bot.status === 'working' ? '#F5F6F8' : bot.status === 'failed' ? RED : null
  return color ? <span className="island-status-dot tw:absolute tw:[left:-1px] tw:[top:-1px] tw:w-1.5 tw:h-1.5 tw:rounded-full tw:[box-shadow:0_0_0_1.5px_var(--island-shape)]" style={{ background: color }} /> : null
}

/** The shortcut on an approval button. */
export const KeyHint = ({ keys }: { keys: string }) => <span aria-hidden className="island-key tw:min-w-4 tw:h-4 tw:box-border tw:[padding:0_3px] tw:[border-radius:5px] tw:[border:1.5px_solid] tw:[opacity:0.55] tw:grid tw:[place-items:center] tw:[font-size:10px]">{keys}</span>

/** A ticker row's icon for the tool's kind. */
export function stepIcon(kind: string) {
  switch (kind) {
    case 'execute':
      return 'terminal'
    case 'edit':
    case 'delete':
    case 'move':
      return 'pencil'
    case 'read':
      return 'doc.text'
    case 'search':
      return 'magnifyingglass'
    case 'fetch':
      return 'globe'
    default:
      return 'ellipsis'
  }
}
