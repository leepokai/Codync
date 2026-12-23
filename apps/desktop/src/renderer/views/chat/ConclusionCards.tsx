import { createContext, useContext, useEffect, useState } from 'react'
import { heldLevel } from '@shared/agent-mode'
import { fill } from '@shared/fill'
import type { Entry } from '@shared/models'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { conclusionCards, type ConclusionCard } from './conversation-state'
import { LevelMark } from './LevelMark'
import { MarkdownText } from './Markdown'
import { MessageFold } from './MessageFold'

/** The message a capsule led to, whose conclusion shows whole; a new object for each asking. */
export const LedTo = createContext<{ entryId: string } | null>(null)

/** What each exchange came to stays on the message it ended with. */
export function RoundReports({ entry }: { entry: Entry }) {
  const ledTo = useContext(LedTo)
  const unfolded = ledTo?.entryId === entry.id ? ledTo : null
  return conclusionCards(entry.data.reports ?? [], entry.data.text)
    .map((card) => <Conclusion key={card.parts[0]!.report.through} card={card} unfolded={unfolded} />)
}

/** The card of one exchange: what it was about, whose conclusion it is, held below Allow whose words they are too, then
 * its words. `unfolded`: shown whole, however long. */
export function Conclusion({ card, unfolded = null }: { card: ConclusionCard; unfolded?: object | null }) {
  const tr = useTr()
  return (
    <VStack gap={16} className="round-report">
      {card.parts.map((part, i) => (
        <VStack key={part.report.home} gap={10}>
          <VStack gap={2}>
            {i === 0 ? (
              <HStack gap={8} align="flex-start" className="round-report-title">
                <Icon name={card.failed ? 'exclamationmark.triangle.fill' : 'checkmark.circle'} size={16} color={card.failed ? 'var(--danger)' : undefined} />
                <Text size="headline" weight="semibold">{card.topic ?? tr('Conclusion')}</Text>
              </HStack>
            ) : null}
            <ConclusionLine part={part} topped={!!card.topic} failed={card.failed && i === 0} />
          </VStack>
          {part.same ? null : <ConclusionText text={part.report.text} foldable={part.report.foldable} unfolded={unfolded} />}
        </VStack>
      ))}
    </VStack>
  )
}

/** Under the title: whose conclusion it is, and held below Allow whose words they are and at what level. `topped`: the
 * title is the topic, so this says that it is the conclusion. */
function ConclusionLine({ part: { report: { delivery, to, from, level }, topic, same }, topped, failed }: { part: ConclusionCard['parts'][number]; topped: boolean; failed: boolean }) {
  const tr = useTr()
  const held = from ? heldLevel(level) : null
  const whose = !to ? null : delivery === 'history' ? `${to} · ${tr('History only')}` : `${topped ? `${tr('Conclusion')} ` : ''}→ ${to}`
  return (
    <HStack wrap className="round-report-line">
      {failed ? <Text size="footnote" tone="danger">{tr('Failed')}</Text> : null}
      {whose ? <Text size="footnote" tone="secondary">{topic ? `${whose} · ${topic}` : whose}</Text> : null}
      {held ? (
        <HStack as="span" gap={4}>
          <Icon name={held.icon} size={11} color="var(--secondary)" />
          <Text size="footnote" tone="secondary">{fill(tr('From {name}, at {level}'), { name: from!, level: tr(held.label) })}</Text>
        </HStack>
      ) : <LevelMark level={level} />}
      {same ? <Text size="footnote" tone="secondary">↑ {tr('Same as the message above')}</Text> : null}
    </HStack>
  )
}

/** A conclusion's words, as a message's; a long one folds. */
function ConclusionText({ text, foldable, unfolded }: { text: string; foldable?: boolean; unfolded: object | null }) {
  const [expanded, setExpanded] = useState(!!unfolded)
  useEffect(() => { if (unfolded) setExpanded(true) }, [unfolded])
  const words = <MarkdownText text={text} />
  return foldable ? <div><MessageFold fold={{ expanded, toggle: () => setExpanded(!expanded) }}>{words}</MessageFold></div> : words
}
