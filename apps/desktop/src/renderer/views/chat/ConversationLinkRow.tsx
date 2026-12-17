import { useContext } from 'react'
import { fill } from '@shared/fill'
import type { Entry } from '@shared/models'
import { BotAvatar } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { useStore } from '../../store/context'
import { OpenConversation } from './DetailsPanel'
import { conversationSummary } from './conversation-state'

/** The compact line for requests between `botId` and another bot, in its chat or the thread of its that asked: who,
 * never what. Opens their conversation. */
export function ConversationLinkRow({ botId, entries }: { botId: string; entries: Entry[] }) {
  const tr = useTr()
  const store = useStore()
  const open = useContext(OpenConversation)
  const links = entries.map((e) => e.data.conversation!)
  const { id, name } = links.at(-1)!
  const conversation = store.bots.get(id)
  const peer = conversation?.members.find((member) => member !== botId)
  const peerBot = peer ? store.bots.get(peer) : undefined
  const { lead, state, attention, failed } = conversationSummary(links, conversation)
  return (
    <button
      className={failed ? 'press conversation-link failed' : 'press conversation-link'}
      title={tr('Open conversation')}
      onClick={() => {
        analytics.track({ event: 'conversation_opened', from: 'row', found: !!conversation })
        if (conversation) open(conversation.id)
      }}
    >
      {failed ? <Icon name="exclamationmark.triangle.fill" size={10} color="var(--danger)" /> : null}
      <Text size="footnote">{fill(tr(lead), { count: String(links.length) })}</Text>
      {peerBot ? <BotAvatar bot={peerBot} size={18} animated={false} /> : null}
      <Text size="footnote" weight="semibold" tone={failed ? 'danger' : 'text'} truncate>{name}</Text>
      {state ? <Text size="footnote" tone={attention ? 'attention' : 'secondary'}>· {tr(state)}</Text> : null}
      <Icon name="chevron.right" size={10} color="var(--tertiary)" />
    </button>
  )
}
