import { memo, useEffect, useRef, type CSSProperties, type ReactNode } from 'react'
import { isGroup, type Bot } from '@shared/models'
import { outsideStatus } from '@shared/work'
import { dotGrid, dotRadius } from '../lib/dot-grid'
import { avatarColor, palette, useDark, usePixelRatio, useReduceMotion } from '../lib/theme'
import { Icon } from './Icon'
import './avatar.css'
import { AgentIcon } from './AgentIcon'
import { LeadAgentBadge } from './LeadAgentBadge'
import { CustomIcon } from './CustomIcon'

export type Mood = 'idle' | 'working' | 'needsYou' | 'failed'

/** The Grok Bot character silhouettes, in a w×h box. */
export function characterPath(kind: string, w: number, h: number) {
  const p = new Path2D()
  let stroke = 0
  switch (kind) {
    case 'pebble':
      p.ellipse(w / 2, h / 2, w / 2, h * 0.4, 0, 0, Math.PI * 2)
      break
    case 'squircle':
      p.roundRect(w * 0.04, h * 0.04, w * 0.92, h * 0.92, w * 0.3)
      break
    case 'tablet':
      p.roundRect(w * 0.14, 0, w * 0.72, h, w * 0.22)
      break
    case 'wedge':
      p.moveTo(w * 0.5, h * 0.04)
      p.quadraticCurveTo(w * 0.9, h * 0.4, w * 0.98, h * 0.86)
      p.quadraticCurveTo(w * 0.5, h * 1.04, w * 0.02, h * 0.86)
      p.quadraticCurveTo(w * 0.1, h * 0.4, w * 0.5, h * 0.04)
      break
    case 'hex':
      for (let i = 0; i < 6; i++) {
        const a = (i * Math.PI) / 3 - Math.PI / 2
        const x = w / 2 + Math.cos(a) * w * 0.49
        const y = h / 2 + Math.sin(a) * h * 0.49
        if (i === 0) p.moveTo(x, y)
        else p.lineTo(x, y)
      }
      p.closePath()
      stroke = w * 0.08
      break
    case 'cloud':
      p.ellipse(w * 0.275, h * 0.575, w * 0.275, h * 0.275, 0, 0, Math.PI * 2)
      p.moveTo(w, h * 0.575)
      p.ellipse(w * 0.725, h * 0.575, w * 0.275, h * 0.275, 0, 0, Math.PI * 2)
      p.moveTo(w * 0.82, h * 0.4)
      p.ellipse(w * 0.5, h * 0.4, w * 0.32, h * 0.32, 0, 0, Math.PI * 2)
      p.roundRect(w * 0.1, h * 0.5, w * 0.8, h * 0.35, w * 0.15)
      break
    case 'teardrop':
      p.moveTo(w * 0.5, 0)
      p.bezierCurveTo(w * 0.62, h * 0.2, w * 0.94, h * 0.38, w * 0.94, h * 0.62)
      p.arc(w * 0.5, h * 0.62, w * 0.44, 0, Math.PI, false)
      p.bezierCurveTo(w * 0.06, h * 0.38, w * 0.38, h * 0.2, w * 0.5, 0)
      break
    case 'diamond':
      p.moveTo(w * 0.5, h * 0.02)
      p.lineTo(w * 0.98, h * 0.5)
      p.lineTo(w * 0.5, h * 0.98)
      p.lineTo(w * 0.02, h * 0.5)
      p.closePath()
      stroke = w * 0.07
      break
    case 'shield':
      p.moveTo(w * 0.5, h * 0.02)
      p.bezierCurveTo(w * 0.73, h * 0.02, w * 0.92, h * 0.08, w * 0.95, h * 0.22)
      p.bezierCurveTo(w * 0.97, h * 0.5, w * 0.83, h * 0.78, w * 0.5, h * 0.98)
      p.bezierCurveTo(w * 0.17, h * 0.78, w * 0.03, h * 0.5, w * 0.05, h * 0.22)
      p.bezierCurveTo(w * 0.08, h * 0.08, w * 0.27, h * 0.02, w * 0.5, h * 0.02)
      break
    case 'arch':
      p.moveTo(w * 0.08, h * 0.98)
      p.lineTo(w * 0.08, h * 0.48)
      p.bezierCurveTo(w * 0.08, h * 0.18, w * 0.28, h * 0.04, w * 0.5, h * 0.04)
      p.bezierCurveTo(w * 0.72, h * 0.04, w * 0.92, h * 0.18, w * 0.92, h * 0.48)
      p.lineTo(w * 0.92, h * 0.98)
      p.closePath()
      break
    case 'bell':
      p.moveTo(w * 0.5, h * 0.04)
      p.bezierCurveTo(w * 0.8, h * 0.04, w * 0.88, h * 0.28, w * 0.88, h * 0.55)
      p.bezierCurveTo(w * 0.88, h * 0.7, w * 0.94, h * 0.8, w * 0.98, h * 0.92)
      p.quadraticCurveTo(w * 0.5, h * 1.02, w * 0.02, h * 0.92)
      p.bezierCurveTo(w * 0.06, h * 0.8, w * 0.12, h * 0.7, w * 0.12, h * 0.55)
      p.bezierCurveTo(w * 0.12, h * 0.28, w * 0.2, h * 0.04, w * 0.5, h * 0.04)
      break
    case 'crown':
      p.moveTo(w * 0.08, h * 0.88)
      p.lineTo(w * 0.08, h * 0.3)
      p.lineTo(w * 0.22, h * 0.12)
      p.lineTo(w * 0.36, h * 0.3)
      p.lineTo(w * 0.5, h * 0.06)
      p.lineTo(w * 0.64, h * 0.3)
      p.lineTo(w * 0.78, h * 0.12)
      p.lineTo(w * 0.92, h * 0.3)
      p.lineTo(w * 0.92, h * 0.88)
      p.closePath()
      stroke = w * 0.06
      break
    case 'kite':
      p.moveTo(w * 0.5, h * 0.02)
      p.lineTo(w * 0.94, h * 0.34)
      p.lineTo(w * 0.5, h * 0.98)
      p.lineTo(w * 0.06, h * 0.34)
      p.closePath()
      stroke = w * 0.06
      break
    case 'heart':
      p.moveTo(w * 0.5, h * 0.32)
      p.bezierCurveTo(w * 0.42, h * 0.12, w * 0.2, h * 0.08, w * 0.1, h * 0.24)
      p.bezierCurveTo(0, h * 0.4, w * 0.08, h * 0.66, w * 0.5, h * 0.96)
      p.bezierCurveTo(w * 0.92, h * 0.66, w, h * 0.4, w * 0.9, h * 0.24)
      p.bezierCurveTo(w * 0.8, h * 0.08, w * 0.58, h * 0.12, w * 0.5, h * 0.32)
      break
    case 'star':
      for (let i = 0; i < 10; i++) {
        const a = -Math.PI / 2 + (i * Math.PI) / 5
        const rr = i % 2 === 0 ? 0.49 : 0.25
        const x = w / 2 + Math.cos(a) * w * rr
        const y = h / 2 + Math.sin(a) * h * rr
        if (i === 0) p.moveTo(x, y)
        else p.lineTo(x, y)
      }
      p.closePath()
      stroke = w * 0.06
      break
    default: {
      // blob
      const steps = 64
      for (let i = 0; i <= steps; i++) {
        const a = (i / steps) * 2 * Math.PI
        const rr = 0.46 + 0.035 * Math.sin(a * 3 + 0.6)
        const x = w / 2 + Math.cos(a) * w * rr
        const y = h / 2 + Math.sin(a) * h * rr
        if (i === 0) p.moveTo(x, y)
        else p.lineTo(x, y)
      }
      p.closePath()
    }
  }
  return { path: p, stroke }
}

export function CharacterAvatar(props: CharacterProps) {
  return <CustomIcon icon={props.customIcon} size={props.size ?? 40} color={props.tint ?? avatarColor(props.color)}
    fallback={<GeneratedCharacterAvatar {...props} mood={props.customIcon ? 'idle' : props.mood} />} />
}

interface Dot {
  row: number
  col: number
  x: number
  y: number
}

const probe = document.createElement('canvas').getContext('2d')!
const gridCache = new Map<string, Dot[]>()

/** Square-grid dot centers that fall inside the silhouette. */
function grid(shape: string, size: number, cells: number): Dot[] {
  const key = `${shape}|${size}|${cells}`
  const hit = gridCache.get(key)
  if (hit) return hit
  const { path, stroke } = characterPath(shape, size, size)
  const step = size / cells
  const dots: Dot[] = []
  probe.lineWidth = stroke
  probe.lineJoin = 'round'
  for (let row = 0; row < cells; row++) {
    for (let col = 0; col < cells; col++) {
      const x = (col + 0.5) * step
      const y = (row + 0.5) * step
      if (probe.isPointInPath(path, x, y, 'nonzero') || (stroke > 0 && probe.isPointInStroke(path, x, y))) dots.push({ row, col, x, y })
    }
  }
  gridCache.set(key, dots)
  return dots
}

interface CharacterProps {
  customIcon?: import('@shared/custom-icons').CustomIcon
  shape: string
  /** An avatar palette id, or a CSS color with `tint`. */
  color: string
  tint?: string
  size?: number
  mood?: Mood
  /** Draws for a dark ground whatever the system appearance (the notch island is always black). */
  dark?: boolean
}

/**
 * Grok-Bot-style character drawn like the app icon: an even grid of dots shaded as if the
 * silhouette were a ball, with hollow eyes that glance while it works and blink now and then.
 */
const GeneratedCharacterAvatar = memo(function GeneratedCharacterAvatar({ shape, color, tint, size = 40, mood = 'idle', dark: forceDark }: CharacterProps) {
  const canvas = useRef<HTMLCanvasElement>(null)
  const dark = useDark() || forceDark === true
  const reduce = useReduceMotion()
  const ratio = usePixelRatio()
  const fill = tint ?? avatarColor(color)
  // A whole number of device pixels, so the bitmap shows 1:1 and drawCharacter's pixels are the screen's.
  const pixels = Math.max(1, Math.round(size * ratio))

  useEffect(() => {
    const el = canvas.current
    if (!el) return
    el.width = pixels
    el.height = pixels
    const scale = pixels / size
    const ctx = el.getContext('2d')!
    const still = mood === 'idle' || mood === 'failed' || reduce
    // A moving character draws at 30 fps (its light turns slowly), and only while on screen.
    let frame = 0
    let drawn = -Infinity
    let visible = true
    const draw = (time: number) => {
      frame = 0
      if (time - drawn >= 33) {
        drawn = time
        ctx.setTransform(scale, 0, 0, scale, 0, 0)
        ctx.clearRect(0, 0, size, size)
        drawCharacter(ctx, { shape, fill, size, mood, dark, t: still ? 0 : (time / 1000) % 3600, still })
      }
      if (!still && visible) frame = requestAnimationFrame(draw)
    }
    draw(performance.now())
    if (still) return
    const onScreen = new IntersectionObserver(([e]) => {
      visible = e!.isIntersecting
      if (visible && !frame) frame = requestAnimationFrame(draw)
    })
    onScreen.observe(el)
    return () => {
      onScreen.disconnect()
      cancelAnimationFrame(frame)
    }
  }, [shape, fill, size, mood, dark, reduce, pixels])

  return <canvas ref={canvas} aria-hidden style={{ width: pixels / ratio, height: pixels / ratio, display: 'block', flex: 'none' }} />
})

/** Draws one frame of a character at the context's origin (views and menu bar icons). */
export function drawCharacter(
  ctx: CanvasRenderingContext2D,
  { shape, fill, size, mood, dark, t, still }: { shape: string; fill: string; size: number; mood: Mood; dark: boolean; t: number; still: boolean },
) {
  // The grid fits the context's device pixels (its scale).
  const { cells, pitch, first } = dotGrid(size, ctx.getTransform().a || 1)
  const eyeColumns = cells === 7 ? [2, 4] : [3, 6]
  const eyeRowsAll = cells === 7 ? [2, 3] : [3, 4]
  const dots = grid(shape, size, cells)
  const [tr, tg, tb] = palette(dark).text
  const n = parseInt(fill.slice(1), 16)
  const [cr, cg, cb] = [(n >> 16) & 255, (n >> 8) & 255, n & 255]
  // Glance: whole-cell steps left / center / right, like a small display.
  const glance = mood === 'working' ? Math.round(Math.sin((t * 2 * Math.PI) / 3.2) * 1.4) : 0
  const blinking = !still && (t / 4.7) % 1 < 0.035
  const eyeRows = blinking ? eyeRowsAll.slice(-1) : eyeRowsAll
  const eyeCols = eyeColumns.map((c) => c + glance)
  const half = size / 2
  const yaw = mood === 'working' ? t * 1.4 : -0.7
  const lx = Math.sin(yaw) * 0.8
  const ly = 0.55
  const lz = Math.cos(yaw) * 0.5 + 0.6 // never fully behind
  const ll = Math.hypot(lx, ly, lz)
  const centerCol = Math.floor(cells / 2)
  const lowerEyeRow = eyeRowsAll[eyeRowsAll.length - 1]!
  // Open eyes whose outer corners droop, like a sad face.
  const isFailedEye = (d: Dot) => eyeColumns.some((col) => (d.col === col && eyeRowsAll.includes(d.row))
    || (d.row === lowerEyeRow && d.col === col + Math.sign(col - centerCol)))
  for (const d of dots) {
    const isEye = mood === 'failed' ? isFailedEye(d) : eyeCols.includes(d.col) && eyeRows.includes(d.row)
    if (isEye) continue
    const u = (d.x - half) / half
    const v = (half - d.y) / half
    const z = Math.sqrt(Math.max(0.2, 1 - u * u - v * v))
    const nl = Math.hypot(u, v, z)
    let shade = 0.3 + 0.7 * Math.max(0, (u * lx + v * ly + z * lz) / (nl * ll))
    if (mood === 'needsYou') {
      const ripple = 0.5 + 0.5 * Math.sin(Math.hypot(u, v) * 9 - t * 5)
      shade *= 0.6 + 0.4 * ripple
    }
    const x = first + d.col * pitch
    const y = first + d.row * pitch
    const ink = 0.4 + 0.4 * shade
    ctx.beginPath()
    ctx.arc(x, y, dotRadius(pitch, shade, x, y, size), 0, Math.PI * 2)
    ctx.fillStyle = `rgba(${tr},${tg},${tb},${ink})`
    ctx.fill()
    if (shade > 0.6) {
      ctx.fillStyle = `rgba(${cr},${cg},${cb},${(shade - 0.6) / 0.4})`
      ctx.fill()
    }
  }
}

/** A bot's face, as it stands outside its chat: its tasks at work and their cards count (iPhone `Bot.mood`). */
export function moodOf(bot: Bot, animated = true): Mood {
  if (!animated) return 'idle'
  const status = outsideStatus(bot)
  return status === 'needsYou' ? 'needsYou' : status === 'working' ? 'working' : 'idle'
}

export function BotAvatar({ bot, size = 40, animated = true }: { bot: Bot; size?: number; animated?: boolean }) {
  return <CustomIcon icon={bot.customIcon} size={size} color={avatarColor(bot.avatarColor)} fallback={
    <CharacterAvatar shape={bot.avatarShape} color={bot.avatarColor} size={size} mood={moodOf(bot, animated && !bot.customIcon)} />
  } />
}

/**
 * A group's faces, clustered like iMessage: two tucked diagonally, three in a triangle, four in a 2×2 grid; past four
 * the last cell counts the rest. `cell` draws one face at a side length.
 */
function AvatarCluster<T>({ items, size, keyOf, cell }: { items: T[]; size: number; keyOf: (item: T, index: number) => string; cell: (item: T, side: number) => ReactNode }) {
  const place = (index: number, side: number, corner: CSSProperties) => (
    <div key={keyOf(items[index]!, index)} className="avatar-slot" style={corner}>
      {cell(items[index]!, side)}
    </div>
  )
  let content
  switch (items.length) {
    case 0:
      content = (
        <div className="avatar-empty">
          <Icon name="person.2" size={size * 0.4} />
        </div>
      )
      break
    case 1:
      content = cell(items[0]!, size)
      break
    case 2:
      content = [place(1, size * 0.66, { top: 0, right: 0 }), place(0, size * 0.66, { bottom: 0, left: 0 })]
      break
    case 3:
      content = [
        place(0, size * 0.55, { top: 0, left: (size - size * 0.55) / 2 }),
        place(1, size * 0.55, { bottom: 0, left: 0 }),
        place(2, size * 0.55, { bottom: 0, right: 0 }),
      ]
      break
    default:
      content = [
        place(0, size * 0.5, { top: 0, left: 0 }),
        place(1, size * 0.5, { top: 0, right: 0 }),
        place(2, size * 0.5, { bottom: 0, left: 0 }),
        items.length === 4 ? (
          place(3, size * 0.5, { bottom: 0, right: 0 })
        ) : (
          <div key="more" className="avatar-more" style={{ width: size * 0.5, height: size * 0.5, fontSize: size * 0.24 }}>
            +{items.length - 3}
          </div>
        ),
      ]
  }
  return <div aria-hidden className="avatar-frame" style={{ width: size, height: size }}>{content}</div>
}

/** A group chat's face: its members' characters in a cluster. */
export function GroupAvatar({ members, size = 40, animated = true }: { members: Bot[]; size?: number; animated?: boolean }) {
  return <AvatarCluster items={members} size={size} keyOf={(bot) => bot.id} cell={(bot, side) => <BotAvatar bot={bot} size={side} animated={animated} />} />
}

/** A bot's character, or a group's members (Android `BotAvatar`). */
export function BotOrGroupAvatar({ bot, members = [], size = 44, animated = true }: { bot: Bot; members?: Bot[]; size?: number; animated?: boolean }) {
  return isGroup(bot) && !bot.customIcon ? <GroupAvatar members={members} size={size} animated={animated} /> : <BotAvatar bot={bot} size={size} animated={animated} />
}

/** What a roster avatar shows as its face: the bot's character (a group's members), that with its agent's logo in the
 * corner, the agent's picture alone, or a group's members as their agents' pictures (registry ids). */
export type AvatarFace =
  | { kind: 'character' }
  | { kind: 'badge'; registry: string }
  | { kind: 'picture'; registry: string }
  | { kind: 'groupPictures'; registries: string[] }

const characterFace: AvatarFace = { kind: 'character' }

/** Avatar with the needs-you badge (the row's notification dot says what is unread), around its `face`. */
export function AvatarWithStatus({ bot, members = [], size = 44, face = characterFace }: { bot: Bot; members?: Bot[]; size?: number; face?: AvatarFace }) {
  return (
    <div className={`avatar-frame ${bot.lead ? 'lead-avatar' : ''}`} style={{ width: size, height: size }}>
      {face.kind === 'picture' ? (
        <AgentIcon registry={face.registry} size={size} />
      ) : face.kind === 'groupPictures' ? (
        <AvatarCluster items={face.registries} size={size} keyOf={(_, index) => String(index)} cell={(registry, side) => <AgentIcon registry={registry} size={side} />} />
      ) : (
        <BotOrGroupAvatar bot={bot} members={members} size={size} />
      )}
      {face.kind === 'badge' ? (
        <span className="avatar-agent" style={{ width: size * 0.4, height: size * 0.4 }}>
          <AgentIcon registry={face.registry} size={size * 0.28} />
        </span>
      ) : null}
      {bot.lead ? <LeadAgentBadge size={Math.max(12, size * 0.34)} /> : null}
      {outsideStatus(bot) === 'needsYou' ? (
        <div className="avatar-badge needs-you" style={{ width: size * 0.36, height: size * 0.36 }}>
          <Icon name="exclamationmark" size={size * 0.2} weight="black" scaled={false} />
        </div>
      ) : null}
    </div>
  )
}

/** Where a bot's face would be, for a thread without a bot: an empty dashed ring the size of an avatar. */
export function NoBotAvatar({ size = 40 }: { size?: number }) {
  // The system's empty-person mark: a conversation with no one's bot in it, only the agent.
  return (
    <span aria-hidden className="no-bot-avatar" style={{ width: size, height: size }}>
      <Icon name="app.dashed" size={size} color="var(--secondary)" />
    </span>
  )
}
