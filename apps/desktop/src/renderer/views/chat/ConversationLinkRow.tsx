import { useContext } from 'react'
import { fill } from '@shared/fill'
import type { Entry } from '@shared/models'
import { BotAvatar } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { useStore } from '../../store/context'
import { OpenConversation } from './DetailsPanel'
import { conversationState } from './conversation-state'

/** A request between bots, in a bot's own chat: who with, what about and where it stands. Opens their conversation. */
export function ConversationLinkRow({ entry }: { entry: Entry }) {
  const tr = useTr()
  const store = useStore()
  const open = useContext(OpenConversation)
  const link = entry.data.conversation!
  const conversation = store.bots.get(link.id)
  const peer = conversation?.members.find((id) => id !== entry.botId)
  const peerBot = peer ? store.bots.get(peer) : undefined
  const { open: going, state, attention, failed } = conversationState(link.status, conversation)
  const title = fill(tr(going ? 'Talking with {name}' : 'Conversation with {name}'), { name: link.name })
  return (
    <button
      className="press conversation-link"
      title={tr('Open conversation')}
      onClick={() => {
        analytics.track({ event: 'conversation_opened', from: 'row', found: !!conversation })
        if (conversation) open(conversation.id)
      }}
    >
      {peerBot ? <BotAvatar bot={peerBot} size={26} animated={false} /> : <Icon name="bubble.left.and.bubble.right" size={16} color="var(--secondary)" />}
      <VStack as="span" gap={1} align="flex-start" shrink>
        <Text size="callout" weight="semibold" tone="text" truncate>{title}</Text>
        <HStack as="span" gap={4} shrink>
          {entry.data.text ? <Text size="footnote" tone="secondary" truncate>{entry.data.text} ·</Text> : null}
          <Text size="footnote" tone={failed ? 'danger' : attention ? 'attention' : 'secondary'}>{tr(state)}</Text>
        </HStack>
      </VStack>
      <Icon name="chevron.right" size={10} color="var(--tertiary)" />
    </button>
  )
}
