import { useState, type ReactNode } from 'react'
import { Reveal } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Action } from '../../components/Primitives'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'

/** One quiet centered line that stands for the rows it opens in place. */
export function FoldLine({ label, onOpen, children }: { label: string; onOpen: () => void; children: ReactNode }) {
  const [open, setOpen] = useState(false)
  return (
    <VStack align="center" className="fold-line">
      <Action className="press fold-line-toggle" data-toggles-row aria-expanded={open} onClick={() => {
        if (!open) onOpen()
        setOpen(!open)
      }}>
        <Text size="footnote" tone="secondary">{label}</Text>
        <span className={`disclosure-chevron${open ? ' open' : ''}`}><Icon name="chevron.right" size={9} color="var(--tertiary)" /></span>
      </Action>
      <Reveal show={open}><VStack align="center" gap={4}>{children}</VStack></Reveal>
    </VStack>
  )
}
