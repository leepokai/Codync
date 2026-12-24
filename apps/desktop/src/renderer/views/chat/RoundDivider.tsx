import { fill } from '@shared/fill'
import type { RoundInfo } from '@shared/models'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { STATE_WORDS } from './conversation-state'
import { FoldLine } from './FoldLine'
import { LevelMark } from './LevelMark'

/** Where a round of a page begins: what it is about, how it stands and what it is held to, between two hairlines; under
 * it the records it began with. */
export function RoundDivider({ round: { topic, state, level, carries } }: { round: RoundInfo }) {
  const tr = useTr()
  const count = carries.length
  return (
    <VStack className="round-divider">
      <HStack gap={12} className="round-divider-line" role="separator">
        <HStack as="span" gap={8} className="round-divider-title">
          {topic ? <Text size="footnote" weight="semibold" tone="text" truncate title={topic}>{topic}</Text> : null}
          {state ? <Text size="footnote" tone={state === 'failed' ? 'danger' : 'secondary'} className="round-divider-state">{tr(STATE_WORDS[state])}</Text> : null}
          <LevelMark level={level} />
        </HStack>
      </HStack>
      {count ? (
        <FoldLine
          label={count === 1 ? tr("Carries the last round's record") : fill(tr("Carries the last {count} rounds' records"), { count: String(count) })}
          onOpen={() => analytics.track({ event: 'conversation_unfolded', what: 'records', count })}
        >
          {carries.map((before) => (
            <HStack key={before.n} gap={6} className="round-record">
              {before.topic ? <Text size="footnote" tone="text" truncate title={before.topic}>{before.topic}</Text> : null}
              {before.state ? <Text size="footnote" tone={before.state === 'failed' ? 'danger' : 'secondary'} className="round-divider-state">{tr(STATE_WORDS[before.state])}</Text> : null}
            </HStack>
          ))}
        </FoldLine>
      ) : null}
    </VStack>
  )
}
