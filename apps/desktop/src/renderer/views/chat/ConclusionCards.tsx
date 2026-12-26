import { useState } from 'react'
import type { Conclusion } from '@shared/models'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { LevelMark } from './LevelMark'
import { MarkdownText } from './Markdown'
import { MessageFold } from './MessageFold'

/** What a side of a page handed on, where it did: whose chat or thread it went to, the level it is held to, then its
 * words. */
export function ConclusionCard({ conclusion: { to, level, text, foldable } }: { conclusion: Conclusion }) {
  const tr = useTr()
  return (
    <VStack gap={10} className="conclusion-card">
      <VStack gap={2}>
        <HStack gap={8}>
          <Icon name="checkmark.circle" size={16} />
          <Text size="headline" weight="semibold">{tr('Conclusion')}</Text>
        </HStack>
        <HStack wrap className="conclusion-card-line">
          {to ? <Text size="footnote" tone="secondary">→ {to}</Text> : null}
          <LevelMark level={level} />
        </HStack>
      </VStack>
      <Words text={text} foldable={foldable} />
    </VStack>
  )
}

/** Its words, as a message's; long ones fold. */
function Words({ text, foldable }: Pick<Conclusion, 'text' | 'foldable'>) {
  const [expanded, setExpanded] = useState(false)
  const words = <MarkdownText text={text} />
  return foldable ? <div><MessageFold fold={{ expanded, toggle: () => setExpanded(!expanded) }}>{words}</MessageFold></div> : words
}
