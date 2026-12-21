import { Action } from '../../components/Primitives'
import { useEffect } from 'react'
import type { ArtifactCard as Card } from '@shared/artifacts'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { ArtifactFrame } from './ArtifactParts'

/** An artifact in the chat (Grok Bot's artifact card): the top of its newest version over its title. Opens the artifact. */
export function ArtifactCard({ botId, card, open }: { botId: string; card: Card; open: () => void }) {
  const tr = useTr()
  const store = useStore()
  const artifact = store.artifacts.byId.get(card.id)
  const html = store.artifacts.html.get(card.id)
  const title = artifact?.title ?? card.title
  const newest = artifact?.updatedAt
  useEffect(() => store.artifacts.load(store.client, botId, card.id, card.updatedAt), [store, store.client, botId, card.id, card.updatedAt, newest])
  return (
    <Action className="artifact-card tw:flex tw:flex-col tw:w-95 tw:max-w-full tw:text-left tw:[border:1px_solid_var(--border)] tw:[border-radius:var(--radius-l)] tw:overflow-hidden tw:[transition:transform_var(--press)] tw:active:[transform:scale(0.98)]" onClick={open} aria-label={`${title}, ${tr('Artifact')}`}>
      <div className="artifact-card-preview tw:relative tw:h-55 tw:[clip-path:inset(0_round_calc(var(--radius-l)_-_1px)_calc(var(--radius-l)_-_1px)_0_0)]">{html ? <ArtifactFrame id={card.id} html={html} title={title} preview /> : null}</div>
      <HStack gap={12} className="artifact-card-footer tw:py-3 tw:px-3.5 tw:[border-top:1px_solid_var(--border)]">
        <Icon name="chart.bar.doc.horizontal" size={26} color="var(--secondary)" />
        <VStack shrink>
          <Text size="subheadline" weight="semibold" truncate>{title}</Text>
          <Text size="caption" tone="secondary">{tr('Artifact')}</Text>
        </VStack>
      </HStack>
    </Action>
  )
}
