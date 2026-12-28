import { useState, type ReactNode } from 'react'
import { Reveal } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Action } from '../../components/Primitives'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'

/** One quiet line that stands for the rows it opens in place: centered, or at the left edge (`leading`): under the message it belongs to, among what the agent did. */
export function FoldLine({ label, expandedLabel = label, leading = false, onOpen, children }: { label: string; expandedLabel?: string; leading?: boolean; onOpen: () => void; children: ReactNode }) {
  const [open, setOpen] = useState(false)
  return (
    <VStack align={leading ? 'flex-start' : 'center'} className={leading ? 'fold-line leading' : 'fold-line'}>
      <Action className="press fold-line-toggle" data-toggles-row aria-expanded={open} onClick={() => {
        if (!open) onOpen()
        setOpen(!open)
      }}>
        <Text size="footnote" tone="secondary">{open ? expandedLabel : label}</Text>
        <span className={`disclosure-chevron${open ? ' open' : ''}`}><Icon name="chevron.right" size={9} color="var(--tertiary)" /></span>
      </Action>
      <Reveal show={open}><VStack align={leading ? 'stretch' : 'center'} gap={leading ? 10 : 4}>{children}</VStack></Reveal>
    </VStack>
  )
}
