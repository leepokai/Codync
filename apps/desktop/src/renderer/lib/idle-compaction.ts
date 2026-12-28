import type { CompactionSizes, IdleAdvice } from '@shared/models'
import { fill } from '../../shared/fill.ts'
import type { MenuItem } from '../components/Menu'
import { sizeLabel } from './compaction-sizes.ts'

/** When *Compact while idle* runs: the user's own time (minutes) and size (tokens), null for the recommended ones, with
 *  what the host says of both. `set` saves one. */
export interface IdleChoice {
  after: number | null
  size: number | null
  advice: IdleAdvice
  set: (patch: IdleChoicePatch) => void
}

export type IdleChoicePatch = { idleCompactionAfter: number | null } | { idleCompactionSize: number | null }

/** Which of the two the user types. */
export type IdleValue = 'idleTime' | 'idleSize'

type Tr = (text: string) => string

/** Minutes in words, whole hours as hours. */
export function minutesLabel(minutes: number, tr: Tr): string {
  const [count, one, more] = minutes % 60 === 0 ? [minutes / 60, '1 hour', '{count} hours'] : [minutes, '1 minute', '{count} minutes']
  return count === 1 ? tr(one) : fill(tr(more), { count: String(count) })
}

/** What the user typed, in minutes, held to what the host takes; null when it isn't a time. */
export function parseTypedMinutes(text: string, { min, max }: IdleAdvice['minutes']): number | null {
  const minutes = Number(text.trim())
  return text.trim() && Number.isFinite(minutes) && minutes > 0 ? Math.min(Math.max(Math.round(minutes), min), max) : null
}

/** What a time, or a size, of the user's own costs, in the host's words; null where nothing. */
const timeNote = (advice: IdleAdvice, minutes: number) => advice.time.past.findLast((p) => minutes >= p.minutes)?.note ?? null
const sizeNote = ({ size }: IdleAdvice, tokens: number) => (tokens < size.tokens ? size.under : null)

/** A reason whose date stays on one line: Chromium breaks a line after a hyphen between digits. */
const unbroken = (reason: string) => reason.replace(/(?<=\d)-(?=\d)/g, '\u2011')

const recommended = (value: string, tr: Tr) => fill(tr('Recommended · {value}'), { value })
const withNote = (value: string, note: string | null, tr: Tr) => (note ? `${value} · ${tr(note)}` : value)
const recommendedTime = (advice: IdleAdvice, tr: Tr) => recommended(tr(advice.time.text), tr)
const recommendedSize = (advice: IdleAdvice, tr: Tr) => recommended(sizeLabel(advice.size.tokens), tr)

/** How long the chat is idle first: the recommended time, or the user's own with what it costs. */
export const idleTimeText = ({ after, advice }: IdleChoice, tr: Tr) =>
  after === null ? recommendedTime(advice, tr) : withNote(minutesLabel(after, tr), timeNote(advice, after), tr)

/** From what size on, said the same way. */
export const idleSizeText = ({ size, advice }: IdleChoice, tr: Tr) =>
  size === null ? recommendedSize(advice, tr) : withNote(sizeLabel(size), sizeNote(advice, size), tr)

/** The rows under *Compact while idle* while it is on: how long the chat is idle first and from what size on, each with
 *  its value below the name and a submenu of the recommended one with the reason, the listed ones and one the user
 *  types (`custom`). What a listed one costs is said before it is picked. */
export function idleRows(choice: IdleChoice, sizes: CompactionSizes | null, custom: (what: IdleValue) => void, tr: Tr): MenuItem[] {
  const { after, size, advice, set } = choice
  const times = advice.minutes.presets
  const time = times.map((minutes, i): MenuItem => {
    const note = timeNote(advice, minutes)
    const starts = i === 0 || note !== timeNote(advice, times[i - 1])
    return {
      title: minutesLabel(minutes, tr), verbatim: true, selected: after === minutes, action: () => set({ idleCompactionAfter: minutes }),
      ...(starts && { divider: true, heading: note ?? undefined }),
    }
  })
  const listed = sizes?.presets.map((tokens, i): MenuItem => ({
    title: sizeLabel(tokens), verbatim: true, detail: sizeNote(advice, tokens) ?? undefined, divider: i === 0, selected: size === tokens,
    action: () => set({ idleCompactionSize: tokens }),
  }))
  return [
    {
      title: 'Idle time', detail: idleTimeText(choice, tr),
      submenu: [
        { title: recommendedTime(advice, tr), verbatim: true, detail: unbroken(advice.time.reason), selected: after === null, action: () => set({ idleCompactionAfter: null }) },
        ...time,
        { title: 'Custom time…', divider: true, selected: after !== null && !times.includes(after), action: () => custom('idleTime') },
      ],
    },
    {
      title: 'Chat size', detail: idleSizeText(choice, tr),
      submenu: [
        { title: recommendedSize(advice, tr), verbatim: true, detail: advice.size.reason, selected: size === null, action: () => set({ idleCompactionSize: null }) },
        ...(listed
          ? [...listed, { title: 'Custom size…', divider: true, selected: size !== null && !sizes?.presets.includes(size), action: () => custom('idleSize') }]
          : [{ title: "Sizes show after the bot's next reply", disabled: true, divider: true, action: () => {} }]),
      ],
    },
  ]
}
