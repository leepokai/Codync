import { Action } from '../../components/Primitives'
import { useContext, type ReactNode } from 'react'
import { levelOf } from '@shared/agent-mode'
import { fill } from '@shared/fill'
import type { Bot, Entry } from '@shared/models'
import { BotAvatar } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { useStore } from '../../store/context'
import { OpenConversation } from './DetailsPanel'
import { capsule } from './conversation-state'

const conversationCapsuleStyle = [
  'conversation-capsule tw:flex tw:items-center tw:gap-1.5 tw:max-w-full tw:h-7 tw:py-0 tw:px-2.5 tw:rounded-full',
  'tw:bg-field tw:text-secondary tw:whitespace-nowrap tw:[&:hover:enabled]:[background:rgba(var(--text-rgb),_0.08)]',
  'tw:[&.failed]:text-danger',
].join(' ')

/** A conversation in a chat or a thread that is one of its sides (`botId`), from the run of its notices there: who it
 * is with, the level held there and how it stands, never what was said. Opens it. What it settled on goes under it. */
export function ConversationCapsule({ botId, entries }: { botId: string; entries: Entry[] }) {
  const tr = useTr()
  const store = useStore()
  const open = useContext(OpenConversation)
  const id = entries.findLast((e) => e.data.conversation)?.data.conversation!.id ?? entries.at(-1)!.data.conclusion?.conversation
  const conversation = id ? store.bots.get(id) : undefined
  const { lead, count, name, app, state, attention, failed, working, level, conclusion } = capsule(entries, conversation)
  const other = conversation?.members.find((member) => member !== botId)
  const { label, place } = conversation?.conversation?.peer ?? {}
  return (
    <VStack align="center" gap={6} className="conversation-settled tw:max-w-full tw:my-0 tw:mx-auto tw:py-1.5 tw:px-0">
      <Action
        className={failed ? `press ${conversationCapsuleStyle} failed` : `press ${conversationCapsuleStyle}`}
        title={tr('Open conversation')}
        disabled={!conversation}
        onClick={() => {
          analytics.track({ event: 'conversation_opened', from: 'row', found: !!conversation })
          if (conversation) {
            store.jumpToExchange(conversation.id, entries.find((e) => e.data.conversationAnchor)?.data.conversationAnchor)
            open(conversation.id)
          }
        }}
      >
        {failed ? <Icon name="exclamationmark.triangle.fill" size={10} color="var(--danger)" /> : null}
        <SideMark id={other} conversation={conversation} />
        <Text size="footnote">{fill(tr(lead), { count: String(count) })}</Text>
        <Text size="footnote" weight="semibold" tone={failed ? 'danger' : 'text'} truncate>{label ?? name}</Text>
        {place ? <Text size="footnote" tone="secondary">{fill(tr('on {computer}'), { computer: place })}</Text> : null}
        {app ? <Text size="footnote" tone="secondary">· {app}</Text> : null}
        {working ? (
          <span className="conversation-orb tw:flex tw:flex-none" role="img" aria-label={tr('Working')} title={tr('Working')}><ThinkingOrb size={13} color="var(--secondary)" /></span>
        ) : state ? <Text size="footnote" tone={attention ? 'attention' : failed ? 'danger' : 'secondary'}>· {tr(state)}</Text> : null}
        {attention ? <span className="conversation-orb tw:flex tw:flex-none"><ThinkingOrb state="listening" size={14} color="var(--warning)" /></span> : null}
        <LevelMark level={level} />
        {conversation ? <Icon name="chevron.right" size={10} color="var(--tertiary)" /> : null}
      </Action>
      {conclusion ? <Text size="footnote" tone="secondary" className="conversation-conclusion tw:max-w-130 tw:text-center tw:whitespace-pre-wrap tw:wrap-anywhere">{conclusion.text}</Text> : null}
      {conclusion && heldLevel(conclusion.level) ? <Text size="caption" tone="tertiary">{fill(tr('From {name}, at {level}'), { name: conclusion.from, level: tr(heldLevel(conclusion.level)!.label) })}</Text> : null}
    </VStack>
  )
}

/** The same capsule, larger, at the top of the conversation itself: both sides and the level. */
export function ConversationHeader({ conversation }: { conversation: Bot }) {
  const { name, members, conversation: talk } = conversation
  return (
    <HStack as="span" gap={7} className="conversation-header tw:min-w-0">
      <HStack as="span" gap={0} className="conversation-pair tw:flex-none">{members.map((id) => <SideMark key={id} id={id} conversation={conversation} />)}</HStack>
      <VStack gap={1} className="tw:min-w-0">
        <Text size="body" weight="medium" tone="text" truncate>{talk?.topic ?? name}</Text>
        {talk?.topic && talk.topic !== name ? <Text size="caption" tone="secondary" truncate>{name}</Text> : null}
      </VStack>
      <LevelMark level={talk?.level ?? null} />
    </HStack>
  )
}

/** A level below Allow; nothing for Allow or one this app doesn't know. */
const heldLevel = (level: string | null | undefined) => {
  const shown = levelOf(level)
  return shown?.label === 'Allow' ? null : shown
}

/** Under the box in a conversation held below Allow: what the user types there is held too. `home`: to the bot's own
 * chat, which never is. */
export function HeldCaption({ conversation, home }: { conversation: Bot; home?: () => void }): ReactNode {
  const tr = useTr()
  const level = heldLevel(conversation.conversation?.level)
  if (!level) return null
  return (
    <HStack justify="center" gap={4} className="conversation-held tw:[padding:4px_0_6px]">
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

/** A level as an icon and one word, in quiet ink; nothing for a level this app doesn't know. */
function LevelMark({ level }: { level: string | null }) {
  const tr = useTr()
  const shown = levelOf(level)
  if (!shown) return null
  return (
    <HStack as="span" gap={3} className="conversation-level tw:flex-none">
      <Icon name={shown.icon} size={11} color="var(--secondary)" />
      <Text size="footnote" weight="medium" tone="secondary">{tr(shown.label)}</Text>
    </HStack>
  )
}

/** Both sides' reports stay at the end of the exchange they cover. */
export function RoundReports({ entry }: { entry: Entry }) {
  const tr = useTr()
  return entry.data.reports?.map(report => (
    <VStack key={report.home + report.through} gap={8} className="round-report tw:w-full tw:py-3.5 tw:px-4 tw:my-2 tw:[border-radius:var(--radius-l)] tw:bg-field tw:wrap-anywhere">
      <HStack gap={8}>
        <Icon name="checkmark.circle" size={16} />
        <Text size="subheadline" weight="semibold">{tr('Conclusion')}{report.delivery === 'history' ? ` · ${report.to} · ${tr('History only')}` : ` → ${report.to}`}</Text>
        <LevelMark level={report.level ?? null} />
      </HStack>
      {report.text.trim() === entry.data.text?.trim()
        ? <Text size="footnote" tone="secondary">↑ {tr('Same as the message above')}</Text>
        : <Text size="body" className="report-text tw:whitespace-pre-wrap">{report.text}</Text>}
    </VStack>
  ))
}
