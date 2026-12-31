import { Action } from '../../components/Primitives'
import { useContext, useState, type ReactNode } from 'react'
import { heldLevel } from '@shared/agent-mode'
import { fill } from '@shared/fill'
import type { Asked, Bot, Entry } from '@shared/models'
import { Reveal } from '../../components/Controls'
import { GroupAvatar } from '../../components/Avatar'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { useStore, useStoreRef } from '../../store/context'
import { AnswerMark } from './AnswerMark'
import { capsuleState, linkOf, markOf, namedIn, sidesOf, talkName } from './conversation-state'
import { FoldLine } from './FoldLine'
import { LevelMark } from './LevelMark'
import { MarkdownText } from './Markdown'
import { OpenBeside } from './panel-opener'
import { PartyMark } from './PartyMark'

/** One round of a conversation, or work handed out, in a chat or a thread of the bot `owner`: who it is with, what it is
 * about, how it stands and what it is held to; never what was said. Opens the page at that round. One with no page to
 * open shows what came of it under it. */
export function ConversationCapsule({ owner, entry }: { owner: string; entry: Entry }) {
  const tr = useTr()
  const store = useStore()
  const beside = useContext(OpenBeside)
  const [shown, setShown] = useState(false)
  const link = linkOf(entry)!
  const page = link.id ? store.bots.get(link.id) : undefined
  const { words, attention, waiting, failed } = capsuleState(link, page)
  const mark = markOf(link, owner, store.bots)
  const { label, place } = page?.conversation?.peer ?? {}
  const inPlace = page ? undefined : link.words
  return (
    <VStack align="center" className="conversation-row">
      <Action
        className={failed ? 'press conversation-capsule failed' : 'press conversation-capsule'}
        title={inPlace ? tr(shown ? 'Show less' : 'Show more') : page ? tr('Open conversation') : undefined}
        aria-expanded={inPlace ? shown : undefined}
        data-toggles-row={inPlace ? true : undefined}
        disabled={page ? !beside : !inPlace}
        onClick={() => {
          if (!inPlace || !shown) analytics.track({ event: 'conversation_opened', from: 'row', found: !!page, concluded: !!link.brought })
          if (page) {
            store.jumpToExchange(page.id, entry.data.conversationAnchor)
            beside?.conversation(page.id)
          } else setShown(!shown)
        }}
      >
        {failed ? <Icon name="exclamationmark.triangle.fill" size={10} color="var(--danger)" /> : null}
        {link.group && page ? <GroupAvatar members={store.members(page)} size={18} animated={false} /> : null}
        {mark === 'thread' ? <Icon name="text.bubble" size={12} color="var(--secondary)" /> : mark ? <PartyMark bot={mark} size={18} /> : null}
        {link.with ? <Several all={link.with} /> : <Text size="footnote" weight="semibold" tone={failed ? 'danger' : 'text'} truncate>{label ?? link.name}</Text>}
        {place ? <Text size="footnote" tone="secondary">{fill(tr('on {computer}'), { computer: place })}</Text> : null}
        {link.app ? <Text size="footnote" tone="secondary">· {link.app.label}</Text> : null}
        {link.topic ? <Text size="footnote" tone="text" truncate="first">· {link.topic}</Text> : null}
        {words ? <Text size="footnote" tone={attention ? 'attention' : failed ? 'danger' : 'secondary'}>· {tr(words)}</Text> : null}
        {waiting ? <span className="conversation-orb" aria-hidden><ThinkingOrb size={13} color="var(--secondary)" /></span> : null}
        {attention ? <span className="conversation-orb" aria-hidden><ThinkingOrb state="listening" size={14} color="var(--warning)" /></span> : null}
        <LevelMark level={link.level} />
        {page ? <Icon name="chevron.right" size={10} color="var(--tertiary)" /> : null}
        {inPlace ? <span className={shown ? 'conversation-chevron open' : 'conversation-chevron'}><Icon name="chevron.down" size={10} color="var(--tertiary)" /></span> : null}
      </Action>
      {inPlace ? <Reveal show={shown}><div className="conclusion-card"><MarkdownText text={inPlace} /></div></Reveal> : null}
    </VStack>
  )
}

/** Those a capsule of several leads to: three by name, each with how it stands, and how many of all have answered. */
function Several({ all }: { all: Asked[] }) {
  const store = useStoreRef()
  const { shown, more, answered } = namedIn(all)
  return (
    <span className="capsule-several truncate">
      {shown.map(({ id, bot, name, state }) => {
        const mark = store.bots.get(bot ?? '')
        return (
          <HStack as="span" key={id} gap={4} className="capsule-side">
            {mark ? <PartyMark bot={mark} size={18} /> : null}
            <Text size="footnote" weight="semibold" tone="text" truncate>{name}</Text>
            <AnswerMark state={state} />
          </HStack>
        )
      })}
      {more ? <Text size="footnote" tone="secondary" tabular>+{more} · {answered}/{all.length}</Text> : null}
    </span>
  )
}

/** Rounds in a row that are over and brought nothing here: one line, which opens to their capsules. */
export function MoreRounds({ owner, entries }: { owner: string; entries: Entry[] }) {
  const tr = useTr()
  const count = entries.length
  return (
    <FoldLine
      expandedLabel={count === 1 ? tr('Collapse 1 round') : fill(tr('Collapse {count} rounds'), { count: String(count) })}
      label={count === 1 ? tr('1 more round') : fill(tr('{count} more rounds'), { count: String(count) })}
      onOpen={() => analytics.track({ event: 'conversation_unfolded', what: 'talks', count })}
    >
      {entries.map((entry) => <ConversationCapsule key={entry.id} owner={owner} entry={entry} />)}
    </FoldLine>
  )
}

/** At the top of the conversation itself: both sides on one line, with as much room each, or the marks and names of more,
 * and what it is held to. What each round is about is on its divider. */
export function ConversationHeader({ conversation }: { conversation: Bot }) {
  const store = useStore()
  const sides = sidesOf(conversation, store.bots)
  const name = (text: string) => <Text size="body" weight="medium" tone="text" truncate>{text}</Text>
  const [left, right, ...more] = sides
  return (
    <HStack as="span" gap={8} className="conversation-header">
      {more.length ? (
        <>
          <span className="party-marks">{[...new Set(sides.flatMap((side) => side.bot ?? []))].map((bot) => <PartyMark key={bot.id} bot={bot} size={18} />)}</span>
          {name(talkName(conversation, store.bots))}
        </>
      ) : left && right ? (
        <span className="conversation-sides">
          <HStack as="span" gap={8}>{left.bot ? <PartyMark bot={left.bot} size={18} /> : null}{name(left.name)}</HStack>
          <Text size="body" tone="tertiary">⇄</Text>
          {/* Both of one bot: its avatar is there already. */}
          <HStack as="span" gap={8}>{right.bot && right.bot !== left.bot ? <PartyMark bot={right.bot} size={18} /> : null}{name(right.name)}</HStack>
        </span>
      ) : name(conversation.name)}
      <LevelMark level={conversation.conversation?.level} />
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
