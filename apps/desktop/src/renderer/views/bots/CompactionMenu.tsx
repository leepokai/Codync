import type { ReactNode } from 'react'
import type { CompactionSizes, CompactionThreshold } from '@shared/models'
import { DropdownMenu } from '../../components/Controls'
import { Dialog, DialogField } from '../../components/Overlay'
import { compactionLabel, compactionMenu, compactionValue, fitSize, parseTypedSize } from '../../lib/compaction-options'
import { useTr } from '../../lib/use-language'

/** The bot's Summarize long chats: when the chat is summarized, as it is set where the bot's model is picked. */
export interface Compaction {
  selection: CompactionThreshold
  sizes: CompactionSizes | null
  /** The size the agent compacts at by the user's settings (`Bot.agentCompactSize`), shown for Auto. */
  own: number | null
  pick: (threshold: CompactionThreshold) => void
}

/** The threshold's menu in the model panel's footer, its button `children(value)`: the short value
 *  (`compactionValue`), with the setting's name, its full choice and what it does on hover. Custom size calls
 *  `onCustom` with the size to start from, for the caller's `CustomSizeDialog`. */
export function CompactionMenu({ selection, sizes, own, pick, onCustom, className, children }: Compaction & {
  onCustom: (text: string) => void
  className: string
  children: (value: string) => ReactNode
}) {
  const tr = useTr()
  const shown = (l: { title: string; verbatim: boolean }) => (l.verbatim ? l.title : tr(l.title))
  const full = compactionLabel(selection, own)
  const choice = shown(full) + (full.own ? ` · ${full.own}` : '')
  const tooltip = `${tr('Summarize long chats')}: ${choice}\n${tr('Auto uses the agent\'s own summarization when it is verified; otherwise Codync protects the chat at Proactive. The other choices have Codync summarize sooner.')}`
  return (
    <DropdownMenu title={tooltip} className={className}
      items={() => compactionMenu(selection, sizes, pick, () => onCustom(typeof selection === 'number' ? String(selection / 1000) : ''))}>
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

/** "Custom size": a number of thousands of tokens, held to what the window takes. Open while `text` is set. */
export function CustomSizeDialog({ text, sizes, onText, onClose, onSave }: {
  text: string | null
  sizes: CompactionSizes
  onText: (text: string) => void
  onClose: () => void
  onSave: (tokens: number) => void
}) {
  const tr = useTr()
  const typed = parseTypedSize(text ?? '')
  const save = () => {
    if (typed !== null) onSave(fitSize(sizes, typed))
  }
  return (
    <Dialog open={text !== null} title={tr('Custom size')} message={tr('Thousands of tokens, rounded to 10K, up to what the model holds.')}
      actions={[{ title: 'Save', disabled: typed === null, action: save }]} onClose={onClose}>
      <DialogField value={text ?? ''} placeholder={`${sizes.min / 1000}–${sizes.max / 1000}`} label={tr('Custom size')} inputMode="decimal"
        onChange={onText}
        onSubmit={() => {
          if (typed === null) return
          onClose()
          save()
        }} />
    </Dialog>
  )
}
