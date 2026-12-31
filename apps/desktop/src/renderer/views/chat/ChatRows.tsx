import { Action } from '../../components/Primitives'
import { ConclusionCard } from './ConclusionCards'
import { RoundDivider } from './RoundDivider'
import { HiddenThread, ThreadName } from './ThreadName'
import { AnswerMark } from './AnswerMark'
import { askedBy, twoBots } from './conversation-state'
import { FileDownloadCard, VoiceNotePlayer } from './FileDownloadCard'
import { ArtifactCard } from '../library/ArtifactCard'
import { memo, useContext, useRef, useState } from 'react'
import { groupBotReactions, isGroup, isReplyable, quoteOf, voiceNoteOf, type Bot, type Entry, type ReplyQuote, type SharedFile } from '@shared/models'
import { BotAvatar } from '../../components/Avatar'
import { Button, IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { AnchoredMenu, useContextMenu, type MenuItem, type ReactionPick } from '../../components/Menu'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { messagePreview } from '../../lib/message-preview'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { appFormat } from '@shared/app-format'
import { fill } from '@shared/fill'
import { avatarColor } from '../../lib/theme'
import { useStore as useLiveStore, useStoreRef as useStore } from '../../store/context'
import { QUICK_REACTIONS, type BotStore } from '../../store/bot-store'
import { AttachmentList } from './Attachments'
import { sentText } from './requests'
import { messageCopyItems, textCopyItem, type MessageMenu } from './use-image-actions'
import { callLength, relativeTime } from './chat-items'
import { downloadItem } from './file-card'
import { MarkdownText } from './Markdown'
import { useSelectedPart, useSelectionAtMenu } from './selected-part'
import { DecisionCard } from './DecisionCard'
import { InThread, SentText } from './CommandText'
import { FailedSendLine, failedDeleteItem } from './FailedSendLine'
import { rewindable } from '@shared/rewind'
import { REWIND_ACTION, rewindItem } from './rewind'
import { answerLine, offerOf } from '../bots/project-settings'
import { PermissionCard, ThreadLine } from './PermissionCard'
import { isSettledRequest } from './requests'
import { ConnectionRequestCard } from '../marketplace/ConnectionRequestCard'
import { AgentSwitchNotice, HandoffNotice, SwitchDivider } from './HandoffNotice'
import { ModelFallbackNotice, ResendNotice } from './FallbackNotices'
import { PlanThreadNotice } from './PlanNotice'
import { GroupTaskMessage } from './GroupTaskMessage'
import { FoldLine } from './FoldLine'
import { MessageFold, type Fold } from './MessageFold'
import { Nested, StepRow } from './StepRow'
import { nestedSteps } from './steps'
import { groupTaskOf } from '@shared/group-task'
import { ReplyAuthor } from './reply-author'

export function reactionPick(store: BotStore, entry: Entry): ReactionPick {
  return { emoji: QUICK_REACTIONS, chosen: entry.data.reactions ?? [], toggle: (e) => store.react(entry, e) }
}

/** One chat-visible entry, with what can be done to it. */
export const ChatRow = memo(function ChatRow({ entry, groupStart, chat, onReply, onRewind, openAgent, openArtifact }: {
  entry: Entry
  groupStart: boolean
  chat: Bot | null
  /** Quotes this message in the composer, or the part of it that is selected; absent where the computer can't take replies. */
  onReply?: (quote: ReplyQuote) => void
  /** Asks to rewind the chat to one of the user's messages; absent where the chat can't be rewound (a group, an older computer). */
  onRewind?: (entry: Entry) => void
  /** Opens a bot's Agent settings (a failure notice's "Add a fallback" or "Open Sandbox settings"). */
  openAgent?: (botId: string) => void
  /** Opens an artifact card's artifact over the chat. */
  openArtifact?: (artifactId: string) => void
}) {
  const store = useStore()
  const tr = useTr()
  const selected = useSelectedPart()
  const [expanded, setExpanded] = useState(false)
  const foldable = !!chat?.conversation && entry.data.foldable
  const reply = onReply && isReplyable(entry) ? () => onReply(quoteOf(entry, store.hostSupported ? selected.part() : '')) : undefined
  switch (entry.kind) {
    case 'user':
      return (
        <VStack align="flex-end" gap={4} className={groupStart ? 'chat-row group-start' : 'chat-row'} onPointerDownCapture={selected.keep} onFocus={selected.keepFocused}>
          {chat?.conversation ? <Text size="caption" tone="secondary">{relativeTime.time(entry.createdAt)}</Text> : null}
          {entry.data.fromComputer ? <Text size="caption" tone="secondary">{fill(tr('From {computer}'), { computer: entry.data.fromComputer })}</Text> : null}
          <UserBubble entry={entry} reply={reply} rewind={onRewind && rewindable(entry) ? () => onRewind(entry) : undefined} />
          <ReactionsRow entry={entry} />
        </VStack>
      )
    case 'agent':
      return (
        <VStack align="flex-start" gap={4} className={groupStart ? 'chat-row group-start' : 'chat-row'} onPointerDownCapture={selected.keep} onFocus={selected.keepFocused}>
          {chat && isGroup(chat) && groupStart ? <MessageHead chat={chat} entry={entry} /> : null}
          <AgentBubble entry={entry} reply={reply} openArtifact={openArtifact} fold={foldable ? { expanded, toggle: () => setExpanded(!expanded) } : undefined} />
          <VStack gap={4} className={chat && isGroup(chat) ? 'chat-row-indent' : undefined}>
            <ReactionsRow entry={entry} />
          </VStack>
        </VStack>
      )
    case 'permission':
      return (
        <VStack gap={4} className={isSettledRequest(entry) ? 'chat-row step' : 'chat-row group-start'}>
          {chat && isGroup(chat) ? <AuthorLabel botId={entry.data.author} from={entry.data.fromThread} owned={twoBots(chat)} /> : null}
          <LivePermission entry={entry} />
        </VStack>
      )
    default:
      if (entry.kind === 'notice' && entry.data.decision) return <div className="chat-row group-start"><LiveDecision entry={entry} /></div>
      if (entry.data.connectionRequest) return <div className="chat-row group-start"><ConnectionRequestCard entry={entry} /></div>
      if (entry.data.round) return <div className="chat-row notice"><RoundDivider round={entry.data.round} /></div>
      if (entry.data.conclusion) return <div className="chat-row notice"><ConclusionCard conclusion={entry.data.conclusion} /></div>
      if (entry.data.newSession) return <div className="chat-row notice"><SessionDivider text={entry.data.text ?? 'New session'} /></div>
      if (entry.data.handoff) return <div className="chat-row notice"><HandoffNotice entry={entry} card={entry.data.handoff} /></div>
      if (entry.data.agentSwitch) {
        const change = entry.data.agentSwitch
        return <div className="chat-row notice">{change.manual || (change.label && change.fromName && change.toName) ? <SwitchDivider change={change} /> : <AgentSwitchNotice entry={entry} carried={change.carried} />}</div>
      }
      if (entry.data.resend) return <div className="chat-row notice"><ResendNotice entry={entry} resend={entry.data.resend} /></div>
      if (entry.data.modelFallback) return <div className="chat-row notice"><ModelFallbackNotice change={entry.data.modelFallback} /></div>
      return <div className="chat-row notice"><NoticeRow entry={entry} openSettings={openAgent ? () => openAgent(entry.data.author ?? entry.botId) : undefined} /></div>
  }
})

/** Follows the store: the card shows a spinner while its answer is on its way. */
function LivePermission({ entry }: { entry: Entry }) {
  const store = useLiveStore()
  const call = entry.data.toolCallId
  const result = call && entry.data.status !== 'pending' ? store.allEntries(entry.botId).find((e) => e.kind === 'tool' && e.data.toolCallId === call) : undefined
  return <PermissionCard entry={entry} hostName={store.hostName} answering={store.answering.get(entry.id) ?? null} respond={(o) => store.respond(entry, o)} result={result?.data} />
}

/** The user's press on a choice card, or their own words, on its way to the computer (in a thread, a message to that
 * thread: a card in its transcript carries the thread's own id, which is no bot to send to), and the answer the agent has
 * yet to read, handed over now. */
function LiveDecision({ entry }: { entry: Entry }) {
  const store = useLiveStore()
  const inThread = useContext(InThread)
  return (
    <DecisionCard
      entry={entry}
      answering={store.answering.get(entry.id) ?? null}
      respond={(option) => store.decide(entry, option)}
      reply={(text) => (inThread ? store.sendToThread(inThread.thread, inThread.threadId, text) : store.send(text, entry.botId))}
      sendNow={() => store.steer(entry)}
    />
  )
}

/** Over a bot's message in a group and on a page: who wrote it, whom it asks, each with how its answer stands until it is
 * there, and when. */
function MessageHead({ chat, entry: { data, createdAt } }: { chat: Bot; entry: Entry }) {
  const tr = useTr()
  const store = useLiveStore()
  const peer = chat.conversation?.peer
  const asked = askedBy(chat, data)
  return (
    <HStack gap={8} wrap={asked.length > 0} className="conversation-speaker">
      <AuthorLabel botId={data.author} from={data.fromThread} name={peer?.id === data.author ? peer?.name : undefined} owned={twoBots(chat)} />
      {asked.length ? <Text size="subheadline" tone="tertiary">→</Text> : null}
      {asked.map(({ id, bot, name, state }) => {
        const side = store.bots.get(bot ?? '')
        return (
          <HStack as="span" key={id} gap={4} className="asked-side">
            {side ? <BotAvatar bot={side} size={18} animated={false} /> : null}
            <Text size="subheadline" weight="medium" tone="secondary" truncate style={side ? { color: avatarColor(side.avatarColor) } : undefined}>{name ?? tr('A deleted bot')}</Text>
            {state === 'answered' ? null : <AnswerMark state={state} />}
          </HStack>
        )
      })}
      {data.fromChat ? <Text size="caption" tone="tertiary">{tr('From main chat')}</Text> : null}
      <Text size="caption" tone="secondary">{relativeTime.time(createdAt)}</Text>
    </HStack>
  )
}

/** What led to the answer above it, as one line that opens in place. */
export function StepsLine({ steps }: { steps: Entry[] }) {
  const tr = useTr()
  const count = steps.length
  return (
    <FoldLine
      leading
      label={count === 1 ? tr('1 step') : fill(tr('{count} steps'), { count: String(count) })}
      onOpen={() => analytics.track({ event: 'conversation_unfolded', what: 'steps', count })}
    >
      {nestedSteps(steps).map(({ entry, depth }) => <Nested key={entry.id} depth={depth}><StepRow entry={entry} /></Nested>)}
    </FoldLine>
  )
}

/** Who wrote a message: their avatar and name in their color, or `name` for a bot on another computer. A thread (`from`)
 * is named by its title under its bot's avatar, with its bot's name after it where `owned`: a page with two bots'. */
export function AuthorLabel({ botId, name, from, owned = true }: { botId?: string | null; name?: string; from?: Entry['data']['fromThread']; owned?: boolean }) {
  const store = useStore()
  const bot = store.side(botId) ?? store.bots.get(from?.botId ?? '')
  const style = bot ? { color: avatarColor(bot.avatarColor) } : undefined
  return (
    <HStack gap={8} className="author-label">
      {bot ? <BotAvatar bot={bot} size={26} animated={false} /> : null}
      {from && !from.titleHidden ? <ThreadName from={from} owner={owned ? bot?.name : undefined} style={style} /> : (
        <>
          <Text size="subheadline" weight="medium" tone="secondary" truncate style={style}>{store.authorName(bot?.id ?? botId, name)}</Text>
          {from ? <HiddenThread from={from} /> : null}
        </>
      )}
    </HStack>
  )
}

/**
 * The message a reply quotes, as its first line without Markdown markers: at the top of its bubble, and in the composer while replying.
 * In a bubble (`jumps`) a click brings the quoted message into view.
 */
export function QuoteRow({ quote, className, jumps = false }: { quote: ReplyQuote; className?: string; jumps?: boolean }) {
  const tr = useTr()
  const jump = (from: HTMLElement) => analytics.track({ event: 'quote_opened', found: showMessage(from, quote.id) })
  const style = className ?? 'bubble-quote'
  const content = (
    <>
      <Icon name="text.bubble" size={12} color="var(--secondary)" />
      <Text size="footnote" tone="secondary" truncate grow>{`“${messagePreview(quote.text)}”`}</Text>
    </>
  )
  return jumps
    ? <Action className={style} title={tr('Show the quoted message')} onClick={(e) => jump(e.currentTarget)}>{content}</Action>
    : <HStack gap={6} className={style}>{content}</HStack>
}

/**
 * Scrolls the message `id` of the transcript around `from` to the middle; false when it isn't there.
 * At once, like a find match: a smooth scroll stops short when it reaches the top, where earlier messages load.
 * ponytail: only among the loaded messages, like a needs-you card; load older pages until it is found if
 * quotes of long-gone messages turn out common (`quote_opened` with `found: false`).
 */
function showMessage(from: HTMLElement, id: string): boolean {
  const row = from.closest('[data-find-root]')?.querySelector(`[data-entry-id="${CSS.escape(id)}"]`)
  row?.scrollIntoView({ block: 'center' })
  return !!row
}

/** A message's text with a right-click menu (with quick reactions on top); `items` gets the text selected in it when the menu opened, for its Copy. */
export function Bubble({ className, items, reactions, children }: { className: string; items: (selection: string) => MenuItem[]; reactions?: ReactionPick; children: React.ReactNode }) {
  const menu = useContextMenu()
  const selected = useSelectionAtMenu()
  return (
    <>
      <div
        className={className}
        onPointerDownCapture={selected.keep}
        onContextMenu={(e) => {
          selected.take(e)
          menu.onContextMenu(e)
        }}
      >
        {children}
      </div>
      <AnchoredMenu open={menu.open} onClose={menu.close} point={menu.point} items={() => items(selected.selection())} reactions={reactions} />
    </>
  )
}

/** The centered time label between runs of messages. */
export function TimeSeparator({ date }: { date: number }) {
  const tr = useTr()
  return <Text as="div" size="footnote" tone="tertiary" className="time-separator">{relativeTime.separator(date, tr)}</Text>
}

/** Where the user started a new session: the messages above it stay in sight, but the agent heard none of them. */
function SessionDivider({ text }: { text: string }) {
  const tr = useTr()
  return (
    <HStack gap={10} className="session-divider" role="separator">
      <Text size="footnote" tone="tertiary">{tr(text)}</Text>
    </HStack>
  )
}

export function UserBubble({ entry, reply, rewind }: { entry: Entry; reply?: () => void; rewind?: () => void }) {
  const store = useStore()
  const tr = useTr()
  const [hovering, setHovering] = useState(false)
  const status = entry.data.status
  // A message that didn't go is deleted from its menu, not from a button under it.
  const deletes = (): MenuItem[] => (status === 'failed' ? [failedDeleteItem(() => store.discard(entry))] : [])
  // A picture here has the same menu as the bubble: reactions and Reply, its own copy items in place of Copy.
  const menu: MessageMenu = { items: () => [...(reply ? [{ title: 'Reply', icon: 'arrowshape.turn.up.left', action: reply }] : []), ...deletes()], reactions: reactionPick(store, entry) }
  return (
    <div className="message user" title={appFormat.dateTime(entry.createdAt)} onMouseEnter={() => setHovering(true)} onMouseLeave={() => setHovering(false)}>
      <div className="message-body">
        {entry.data.attachments?.length ? <AttachmentList attachments={entry.data.attachments} botId={entry.botId} menu={menu} /> : null}
        {entry.data.text || entry.data.replyTo ? (
          <Bubble
            className="bubble user selectable"
            reactions={reactionPick(store, entry)}
            items={(selection) => [
              textCopyItem(sentText(entry.data, tr), selection),
              ...(reply ? [{ title: 'Reply', icon: 'arrowshape.turn.up.left', action: reply }] : []),
              ...(rewind ? [rewindItem(rewind)] : []),
              ...deletes(),
            ]}
          >
            {entry.data.replyTo ? <QuoteRow quote={entry.data.replyTo} jumps /> : null}
            <SentText entry={entry} />
          </Bubble>
        ) : null}
        {status && status !== 'sent' ? <UserStatus entry={entry} hovering={hovering} /> : null}
        {/* Beside the bubble, inside its hover region: showing them never changes the height. */}
        <MessageActions className="leading" visible={hovering} reactions={reactionPick(store, entry)} reply={reply} rewind={rewind} copy={messageCopyItems(store, entry)} last={deletes()} />
      </div>
    </div>
  )
}

function UserStatus({ entry, hovering }: { entry: Entry; hovering: boolean }) {
  const tr = useTr()
  const store = useStore()
  switch (entry.data.status) {
    case 'sending':
      return <Text size="caption2" tone="tertiary">{tr(`Sending…`)}</Text>
    case 'failed':
      return <FailedSendLine retry={() => store.retry(entry)} />
    case 'cancelled':
      return <Text size="caption2" tone="tertiary">{tr(`Not sent — stopped`)}</Text>
    default:
      return <Text size="caption" tone="tertiary" className={hovering ? 'user-status-time shown' : 'user-status-time'}>{relativeTime.time(entry.createdAt)}</Text>
  }
}

/** `plain` is a message read outside its chat (a reply in a thread): only Copy and a file's own actions, no
 * reactions or Reply. */
export function AgentBubble({ entry, reply, openArtifact, plain = false, fold }: {
  entry: Entry
  reply?: () => void
  openArtifact?: (artifactId: string) => void
  plain?: boolean
  /** A long message in a conversation between bots: folded to its first lines inside the bubble. */
  fold?: Fold
}) {
  const store = useStore()
  const [hovering, setHovering] = useState(false)
  const voiceNote = voiceNoteOf(entry.data)
  const reactions = plain ? undefined : reactionPick(store, entry)
  const rest = (): MenuItem[] => [
    ...(reply ? [{ title: 'Reply', icon: 'arrowshape.turn.up.left', action: reply }] : []),
  ]
  // A shared picture has the same menu as the bubble: reactions and Reply, its own items in place of Copy.
  // A voice note's player keeps the message's Copy (its text), as on the phones.
  const menu: MessageMenu = { items: rest, reactions }
  const download = (file: SharedFile) => downloadItem(store.fileDownloads.states.get(file.id), () => store.fileDownloads.toggle(store.client, entry.id, file))
  const groupTask = groupTaskOf(entry.data.groupTask)
  const content = entry.data.artifact ? (
    <ArtifactCard botId={entry.botId} card={entry.data.artifact} open={() => openArtifact?.(entry.data.artifact!.id)} />
  ) : voiceNote ? (
    <>
      <VoiceNotePlayer entry={entry} file={voiceNote} menu={{ ...menu, items: () => [...messageCopyItems(store, entry), ...rest()] }} />
      <MarkdownText text={entry.data.text ?? ''} findable />
    </>
  ) : entry.data.files?.length ? (
    <div className="file-message-cards">{entry.data.files.map((file) => <FileDownloadCard key={file.id} entry={entry} file={file} menu={menu} />)}</div>
  ) : groupTask ? (
    <GroupTaskMessage task={groupTask} />
  ) : (
    <MarkdownText text={entry.data.text ?? ''} findable />
  )
  return (
    <div className="message agent" title={appFormat.dateTime(entry.createdAt)} onMouseEnter={() => setHovering(true)} onMouseLeave={() => setHovering(false)}>
      {/* The message the bot answers (`reply_to`), above its bubble. */}
      {entry.data.replyTo ? <QuoteRow quote={entry.data.replyTo} className="bubble-quote agent-quote" jumps /> : null}
      <div className="message-body">
        <Bubble
          className={!voiceNote && (entry.data.files?.length || entry.data.artifact) ? 'file-message' : 'bubble agent'}
          reactions={reactions}
          items={(selection) => [...messageCopyItems(store, entry, selection), ...(voiceNote ? [download(voiceNote)] : []), ...rest()]}
        >
          <ReplyAuthor.Provider value={entry.data.author ?? entry.botId}>
            {fold ? <MessageFold fold={fold}>{content}</MessageFold> : content}
          </ReplyAuthor.Provider>
        </Bubble>
        {reactions ? <MessageActions className="trailing" visible={hovering} reactions={reactions} reply={reply} copy={messageCopyItems(store, entry)} /> : null}
      </div>
      <ThreadLine entry={entry} />
    </div>
  )
}

export function NoticeRow({ entry, openSettings }: { entry: Entry; openSettings?: () => void }) {
  const tr = useTr()
  const text = tr(entry.data.text ?? '')
  if (entry.data.callSeconds !== undefined) {
    return (
      <HStack justify="center" gap={6}>
        <Icon name="waveform" size={10} color="var(--secondary)" />
        <Text size="footnote" tone="secondary" tabular>{text + callLength(entry.data.callSeconds)}</Text>
      </HStack>
    )
  }
  switch (entry.data.style) {
    case 'error':
      return (
        <HStack align="flex-start" gap={8} className="chat-notice-error">
          <Icon name="exclamationmark.triangle.fill" size={10} color="var(--danger)" />
          <VStack gap={10} align="flex-start">
            <Text size="footnote" tone="text" className="selectable">{text}</Text>
            <ThreadLine entry={entry} />
            {openSettings && entry.data.addFallback ? <Button kind="secondary" onClick={openSettings}>{tr('Add a fallback')}</Button> : null}
            {openSettings && entry.data.sandboxSettings ? <Button kind="secondary" onClick={openSettings}>{tr('Open Sandbox settings')}</Button> : null}
          </VStack>
        </HStack>
      )
    default:
      if (entry.data.continueChain) return <ContinueChainNotice entry={entry} text={text} />
      if (entry.data.projectSettings) return <ProjectSettingsOffer entry={entry} text={text} />
      if (entry.data.planThread) return <PlanThreadNotice entry={entry} text={text} />
      return <Text as="div" size="footnote" tone="secondary" className="chat-notice">{text}</Text>
  }
}

/** A chain paused near its usage limit, with Continue to let it go on. */
function ContinueChainNotice({ entry, text }: { entry: Entry; text: string }) {
  const tr = useTr()
  const store = useLiveStore()
  return (
    <VStack gap={8} align="center">
      <Text as="div" size="footnote" tone="secondary" className="chat-notice">{text}</Text>
      {store.answering.has(entry.id) ? <Spinner size={14} /> : <Button kind="secondary" onClick={() => store.continueChain(entry)}>{tr('Continue')}</Button>}
    </VStack>
  )
}

/** An offer of the default project's agent settings: Use project settings / Not now while the bot is still asked,
 * then the answer. */
function ProjectSettingsOffer({ entry, text }: { entry: Entry; text: string }) {
  const tr = useTr()
  const store = useLiveStore()
  const bot = store.bots.get(entry.botId)
  const offer = offerOf(entry.data, bot)
  const actions = store.answering.has(entry.id) ? <Spinner size={14} /> : bot && offer === 'ask' ? (
    <HStack gap={8}>
      <Button onClick={() => store.setProjectSettings(bot, true, entry)}>{tr('Use project settings')}</Button>
      <Button kind="secondary" onClick={() => store.setProjectSettings(bot, false, entry)}>{tr('Not now')}</Button>
    </HStack>
  ) : offer === 'on' || offer === 'off' ? <Text size="caption" tone="tertiary">{tr(answerLine(offer))}</Text> : null
  return (
    <VStack gap={8} align="center">
      <Text as="div" size="footnote" tone="secondary" className="chat-notice selectable">{text}</Text>
      {actions}
    </VStack>
  )
}

/** A message's reactions: the user's (clicking one takes it back), then the bots', each emoji with the avatars of the
 * bots that chose it. */
export function ReactionsRow({ entry }: { entry: Entry }) {
  const store = useStore()
  const tr = useTr()
  const mine = entry.data.reactions ?? []
  const theirs = groupBotReactions(entry.data.botReactions ?? [])
    .map(({ emoji, bots }) => ({ emoji, bots: bots.map((id) => store.side(id)).filter((b): b is Bot => !!b) }))
    .filter((g) => g.bots.length)
  if (!mine.length && !theirs.length) return null
  return (
    <HStack align="stretch" gap={4}>
      {mine.map((emoji) => (
        <Action key={emoji} className="press reaction-chip" title={fill(tr('Remove {emoji}'), { emoji })} aria-label={fill(tr('Remove reaction {emoji}'), { emoji })} onClick={() => store.react(entry, emoji)}>
          <Text size="body">{emoji}</Text>
        </Action>
      ))}
      {theirs.map(({ emoji, bots }) => {
        const label = fill(tr('{names} reacted {emoji}'), { names: bots.map((b) => b.name).join(', '), emoji })
        return (
          <HStack key={`bots-${emoji}`} gap={4} className="reaction-chip" title={label} aria-label={label} role="img">
            <Text size="body">{emoji}</Text>
            <HStack as="span" className="reaction-chip-bots">
              {bots.slice(0, 3).map((b) => (
                <span key={b.id}>
                  <BotAvatar bot={b} size={16} animated={false} />
                </span>
              ))}
            </HStack>
          </HStack>
        )
      })}
    </HStack>
  )
}

/** Compact actions beside the bubble: a reaction strip, reply, rewind (the user's own), Copy and any extra actions. */
function MessageActions({ visible, className, reactions, reply, rewind, copy, last = [] }: {
  visible: boolean
  className: string
  reactions: ReactionPick
  reply?: () => void
  rewind?: () => void
  /** What its Copy is (`copyItems`). */
  copy: MenuItem[]
  /** Last in its More menu (a failed message's Delete), so the keyboard reaches what the right-click menu has. */
  last?: MenuItem[]
}) {
  const tr = useTr()
  const [menu, setMenu] = useState<'reactions' | 'more' | null>(null)
  const smile = useRef<HTMLButtonElement>(null)
  const more = useRef<HTMLButtonElement>(null)
  const direct = copy.length === 1 ? copy[0] : undefined
  const extra = direct ? last : [...copy, ...last]
  const [focused, setFocused] = useState(false)
  const shown = visible || focused || menu !== null
  return (
    <div
      className={`message-actions ${className} ${shown ? 'shown' : ''}`}
      // Only where the keyboard put it: a clicked button keeps the focus after the pointer left the message.
      onFocus={(event) => setFocused(event.target.matches(':focus-visible'))}
      onBlur={(event) => { if (!event.currentTarget.contains(event.relatedTarget)) setFocused(false) }}
    >
      <Action ref={smile} className="message-action" title={tr('Add reaction')} aria-label={tr('Add reaction')} onClick={() => setMenu('reactions')}>
        <Icon name="face.smiling" size={14} />
      </Action>
      {reply ? <IconButton title="Reply" icon="arrowshape.turn.up.left" size={26} onClick={reply} /> : null}
      {rewind ? <IconButton {...REWIND_ACTION} size={26} onClick={rewind} /> : null}
      {direct ? <IconButton title={direct.title} icon="square.on.square" size={26} onClick={direct.action} /> : null}
      {extra.length ? <Action ref={more} className="message-action" title={tr('More message actions')} aria-label={tr('More message actions')} onClick={() => setMenu('more')}>
        <Icon name="ellipsis" size={14} />
      </Action> : null}
      <AnchoredMenu open={menu === 'reactions'} onClose={() => setMenu(null)} anchor={smile} items={() => []} reactions={reactions} />
      <AnchoredMenu
        open={menu === 'more'}
        onClose={() => setMenu(null)}
        anchor={more}
        items={() => extra}
      />
    </div>
  )
}
