import { useState, type ReactNode } from 'react'
import type { Bot, BotDraft, CompactionSizes, CompactionThreshold } from '@shared/models'
import { DropdownMenu, ValueRow } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Dialog, DialogField } from '../../components/Overlay'
import { compactionLabel, compactionMenu, fitSize, parseTypedSize } from '../../lib/compaction-options'
import { useTr } from '../../lib/use-language'

/** When Codync summarizes the chat: a preset or a size the window allows. For a bot whose chat it summarizes. */
export function CompactionRow({ draft, bot, onChange }: {
  draft: BotDraft
  bot: Bot
  onChange: (update: (d: BotDraft) => BotDraft) => void
}) {
  const [typing, setTyping] = useState<string | null>(null)
  const selection = draft.compaction ?? bot.compaction ?? 'off'
  const pick = (compaction: CompactionThreshold) => onChange((d) => ({ ...d, compaction }))
  return (
    <ValueRow label="Summarize long chats" detail="Auto leaves it to the agent, which summarizes once the chat fills up. The others have Codync do it sooner.">
      <CompactionMenu selection={selection} sizes={bot.compactionTokens} own={bot.agentCompactSize} pick={pick} onCustom={setTyping} className="choice-picker outlined">
        {(label) => (
          <>
            <span className="choice-label">{label}</span>
            <Icon name="chevron.down" size={10} weight="semibold" color="var(--secondary)" />
          </>
        )}
      </CompactionMenu>
      {bot.compactionTokens ? (
        <CustomSizeDialog text={typing} sizes={bot.compactionTokens} onText={setTyping} onClose={() => setTyping(null)} onSave={pick} />
      ) : null}
    </ValueRow>
  )
}

/** The threshold's menu, its button showing `children(label)`: in a bot's settings (`CompactionRow`) and the model
 *  panel's footer. Custom size calls `onCustom` with the size to start from, for the caller's `CustomSizeDialog`. */
export function CompactionMenu({ selection, sizes, own, pick, onCustom, className, title, children }: {
  selection: CompactionThreshold
  sizes: CompactionSizes | null
  /** The size the agent compacts at by the user's settings (`Bot.agentCompactSize`), shown beside Auto. */
  own: number | null
  pick: (threshold: CompactionThreshold) => void
  onCustom: (text: string) => void
  className: string
  /** The button's tooltip; the label by default. */
  title?: string
  children: (label: string) => ReactNode
}) {
  const tr = useTr()
  const { title: name, verbatim, own: size } = compactionLabel(selection, own)
  const label = (verbatim ? name : tr(name)) + (size ? ` · ${size}` : '')
  return (
    <DropdownMenu title={title ?? label} className={className}
      items={() => compactionMenu(selection, sizes, pick, () => onCustom(typeof selection === 'number' ? String(selection / 1000) : ''))}>
      {children(label)}
    </DropdownMenu>
  )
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
