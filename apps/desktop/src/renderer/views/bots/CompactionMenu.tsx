import type { ReactNode } from 'react'
import type { CompactionSizes, CompactionThreshold } from '@shared/models'
import { DropdownMenu } from '../../components/Controls'
import { Dialog, DialogField } from '../../components/Overlay'
import { fill } from '@shared/fill'
import { compactionLabel, compactionMenu, compactionTooltip, compactionValue, type CacheSwitch, type CustomValue } from '../../lib/compaction-options'
import { fitSize, parseTypedSize } from '../../lib/compaction-sizes'
import { parseTypedMinutes } from '../../lib/idle-compaction'
import { useTr } from '../../lib/use-language'

/** The bot's Summarize long chats: when the chat is summarized, as it is set where the bot's model is picked, and the
 *  bot's own cache switches (a thread's footer has none). `selection` is null where Codync sets no threshold and only
 *  the cache switch shows. */
export interface Compaction {
  selection: CompactionThreshold | null
  sizes: CompactionSizes | null
  /** The size the agent compacts at by the user's settings (`Bot.agentCompactSize`), shown for Auto. */
  own: number | null
  pick: (threshold: CompactionThreshold) => void
  idle?: CacheSwitch | null
  warm?: CacheSwitch | null
}

/** The threshold's menu in the model panel's footer, with the bot's cache switches below it, its button
 *  `children(value)`: the short value (`compactionValue`), with the setting's name, its full choice, what it does and
 *  the switches' states on hover. A value of the user's own calls `onCustom` with what to start from, for the caller's
 *  `CustomValueDialog`. */
export function CompactionMenu({ selection, sizes, own, pick, idle = null, warm = null, onCustom, className, children }: Compaction & {
  onCustom: (typing: Typing) => void
  className: string
  children: (value: string) => ReactNode
}) {
  const tr = useTr()
  const shown = (l: { title: string; verbatim: boolean }) => (l.verbatim ? l.title : tr(l.title))
  const full = compactionLabel(selection, own)
  const choice = shown(full) + (full.own ? ` · ${full.own}` : '')
  const switches = { idle, warm }
  const tooltip = compactionTooltip(choice, selection !== null, switches, tr)
  const thousands = (tokens: number | null | undefined) => (tokens ? String(tokens / 1000) : '')
  const custom = (what: CustomValue) => {
    const now = { size: thousands(typeof selection === 'number' ? selection : null), idleTime: String(idle?.choice?.after ?? ''), idleSize: thousands(idle?.choice?.size) }
    onCustom({ what, text: now[what] })
  }
  return (
    <DropdownMenu title={tooltip} className={className}
      items={() => compactionMenu(selection, sizes, pick, custom, switches, tr)}>
      {children(compactionShown({ selection, own }, tr))}
    </DropdownMenu>
  )
}

/** The setting's short value in the app's language (`compactionValue`): the menu's button, and the value shown
 *  read-only on a fallback. */
export function compactionShown({ selection, own }: Pick<Compaction, 'selection' | 'own'>, tr: (text: string) => string): string {
  const value = compactionValue(selection, own)
  return value.verbatim ? value.title : tr(value.title)
}

/** A value the user is typing: which one, and the text so far. */
export interface Typing {
  what: CustomValue
  text: string
}

/** One of the menu's values as its dialog asks for it. `read` takes what was typed, null while it isn't one. */
interface Asked {
  title: string
  message: string
  range: [number, number]
  read: (text: string) => number | null
  save: (value: number) => void
}

function asked(what: CustomValue, { sizes, pick, idle }: Compaction, tr: (text: string) => string): Asked | null {
  const choice = idle?.choice
  if (what === 'idleTime') {
    if (!choice) return null
    const { minutes } = choice.advice
    return {
      title: tr('Custom time'), message: fill(tr('Minutes the chat is idle first, from {min} to {max}.'), { min: String(minutes.min), max: String(minutes.max) }),
      range: [minutes.min, minutes.max], read: (text) => parseTypedMinutes(text, minutes), save: (typed) => choice.set({ idleCompactionAfter: typed }),
    }
  }
  if (!sizes) return null
  return {
    title: tr('Custom size'), message: tr('Thousands of tokens, rounded to 10K, up to what the model holds.'), range: [sizes.min / 1000, sizes.max / 1000],
    read: (text) => { const typed = parseTypedSize(text); return typed === null ? null : fitSize(sizes, typed) },
    save: what === 'size' ? pick : (typed) => choice?.set({ idleCompactionSize: typed }),
  }
}

/** A size in thousands of tokens, or a time in minutes, held to what the host takes. Open while `typing` is set. */
export function CustomValueDialog({ typing, compaction, onText, onClose }: {
  typing: Typing | null
  compaction: Compaction
  onText: (typing: Typing) => void
  onClose: () => void
}) {
  const tr = useTr()
  const ask = typing && asked(typing.what, compaction, tr)
  const typed = ask ? ask.read(typing.text) : null
  const save = () => {
    if (typed !== null) ask?.save(typed)
  }
  return (
    <Dialog open={ask !== null} title={ask?.title ?? ''} message={ask?.message} actions={[{ title: 'Save', disabled: typed === null, action: save }]} onClose={onClose}>
      {typing && ask ? (
        <DialogField value={typing.text} placeholder={ask.range.join('–')} label={ask.title} inputMode="decimal"
          onChange={(text) => onText({ ...typing, text })}
          onSubmit={() => {
            if (typed === null) return
            onClose()
            save()
          }} />
      ) : null}
    </Dialog>
  )
}
