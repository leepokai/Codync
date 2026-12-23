import { Action } from '../../components/Primitives'
import { useContext, useState, type ReactNode } from 'react'
import { heldLevel } from '@shared/agent-mode'
import { fill } from '@shared/fill'
import type { Bot, Entry } from '@shared/models'
import { BotAvatar } from '../../components/Avatar'
import { Reveal } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { useStore } from '../../store/context'
import { Conclusion } from './ConclusionCards'
import { anchorOf, capsule, cardOf, otherSide } from './conversation-state'
import { LevelMark } from './LevelMark'
import { OpenBeside } from './panel-opener'

/** A conversation in a chat or a thread of the bot `owner`, from the run of its messages there: who it is with, how it
 * stands and what it is held to, then what it was about; never what was said. Opens it, at the card of what it settled
 * on. One that settled with no conversation to open shows that card under it. */
export function ConversationCapsule({ owner, entries }: { owner: string; entries: Entry[] }) {
  const tr = useTr()
  const store = useStore()
  const beside = useContext(OpenBeside)
  const [shown, setShown] = useState(false)
  const id = entries.findLast((e) => e.data.conversation)?.data.conversation!.id ?? entries.at(-1)!.data.conclusion?.conversation
  const conversation = id ? store.bots.get(id) : undefined
  const { lead, count, name, app, topic, state, attention, failed, working, level, conclusion } = capsule(entries, conversation)
  const other = conversation && otherSide(entries, conversation, owner)
  const { label, place } = conversation?.conversation?.peer ?? {}
  const inPlace = conversation ? null : conclusion
  return (
    <VStack align="center" className="conversation-settled">
      <Action
        className={failed ? 'press conversation-capsule failed' : 'press conversation-capsule'}
        title={tr(!inPlace ? 'Open conversation' : shown ? 'Show less' : 'Show more')}
        aria-expanded={inPlace ? shown : undefined}
        data-toggles-row={inPlace ? true : undefined}
        disabled={conversation ? !beside : !inPlace}
        onClick={() => {
          if (!inPlace || !shown) analytics.track({ event: 'conversation_opened', from: 'row', found: !!conversation, concluded: !!conclusion })
          if (conversation) {
            store.jumpToExchange(conversation.id, anchorOf(entries))
            beside?.conversation(conversation.id)
          } else setShown(!shown)
        }}
      >
        {failed ? <Icon name="exclamationmark.triangle.fill" size={10} color="var(--danger)" /> : null}
        <SideMark id={other} conversation={conversation} />
        {lead ? <Text size="footnote">{fill(tr(lead), { count: String(count) })}</Text> : null}
        <Text size="footnote" weight="semibold" tone={failed ? 'danger' : 'text'} truncate className="conversation-name">{label ?? name}</Text>
        {place ? <Text size="footnote" tone="secondary">{fill(tr('on {computer}'), { computer: place })}</Text> : null}
        {app ? <Text size="footnote" tone="secondary">· {app}</Text> : null}
        {topic ? <Text size="footnote" tone="text" truncate className="conversation-topic">· {topic}</Text> : null}
        {working ? (
          <span className="conversation-orb" role="img" aria-label={tr('Working')} title={tr('Working')}><ThinkingOrb size={13} color="var(--secondary)" /></span>
        ) : state ? <Text size="footnote" tone={attention ? 'attention' : failed ? 'danger' : 'secondary'}>· {tr(state)}</Text> : null}
        {attention ? <span className="conversation-orb"><ThinkingOrb state="listening" size={14} color="var(--warning)" /></span> : null}
        <LevelMark level={level} />
        {conversation ? <Icon name="chevron.right" size={10} color="var(--tertiary)" /> : null}
        {inPlace ? <span className={shown ? 'conversation-chevron open' : 'conversation-chevron'}><Icon name="chevron.down" size={10} color="var(--tertiary)" /></span> : null}
      </Action>
      {inPlace ? <Reveal show={shown}><Conclusion card={cardOf(inPlace, failed)} /></Reveal> : null}
    </VStack>
  )
}

/** The same capsule, larger, at the top of the conversation itself: both sides and what it is held to. What each exchange
 * was about is on its conclusion. */
export function ConversationHeader({ conversation }: { conversation: Bot }) {
  const { name, members, conversation: talk } = conversation
  return (
    <HStack as="span" gap={8} className="conversation-header">
      <HStack as="span" gap={0} className="conversation-pair">{members.map((id) => <SideMark key={id} id={id} conversation={conversation} />)}</HStack>
      <Text size="body" weight="medium" tone="text" truncate>{name}</Text>
      <LevelMark level={talk?.level} />
    </HStack>
  )
}

/** Under the box in a conversation held below Allow: what the user types there is held too. `home`: to the bot's own
 * chat, which never is. */
export function HeldCaption({ conversation, home }: { conversation: Bot; home?: () => void }): ReactNode {
  const tr = useTr()
  const level = heldLevel(conversation.conversation?.level)
  if (!level) return null
  return (
    <HStack justify="center" gap={4} className="conversation-held">
      <Text size="caption" tone="tertiary">{fill(tr('You type at {level} here too'), { level: tr(level.label) })}</Text>
      {home ? <Action className="press" onClick={home}><Text size="caption" tone="secondary">· {tr('Private chat')} ›</Text></Action> : null}
    </HStack>
  )
}

/** The other side's face: a bot's avatar, a thread's mark, nothing for one that isn't on this computer. */
function SideMark({ id, conversation }: { id: string | undefined; conversation: Bot | undefined }) {
  const store = useStore()
  const bot = id ? store.bots.get(id) : undefined
  if (bot) return <BotAvatar bot={bot} size={18} animated={false} />
  if (!conversation?.conversation?.threads.some((t) => t.id === id)) return null
  return <Icon name="text.bubble" size={12} color="var(--secondary)" />
}
