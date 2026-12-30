import { Action } from '../../components/Primitives'
import { memo, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { draftOf, isGroup, isWorking, isWorkingIn, type Bot, type BotDraft, type Entry, type ReplyQuote } from '@shared/models'
import { BotAvatar, GroupAvatar } from '../../components/Avatar'
import { Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Sheet } from '../../components/Overlay'
import { PageFrame } from '../../components/PageFrame'
import { IconSlot } from '../../components/Stack'
import { Text } from '../../components/Text'
import { prefs, usePref } from '../../lib/prefs'
import { connectedThrough } from '../../lib/relay-copy'
import { useTr } from '../../lib/use-language'
import { analytics, useScreenViewed } from '../../store/analytics'
import { useStore } from '../../store/context'
import { UpdateNeededCard } from '../UpdateNeededCard'
import { buildChat, showingRoutineRuns, type ChatItem } from './chat-items'
import { ChatLog } from './ChatLog'
import { talkName } from './conversation-state'
import { ConversationCapsule, ConversationHeader, HeldCaption, MoreRounds } from './ConversationCapsule'
import { CallConversationView, CallLineRow } from '../call/CallRows'
import { hidingCalls } from '@shared/calls'
import { devServerSummary } from '@shared/dev-servers'
import { ChatRow, StepsLine, TimeSeparator } from './ChatRows'
import { RequestRun } from './PermissionCard'
import { DevServerTitle } from './DevServersSection'
import { WorkingTransition } from './WorkingTransition'
import { CreatedBotNotice } from './CreatedBotNotice'
import { RoutineNotice } from './RoutineNotice'
import { Composer } from './Composer'
import { QueuedMessages } from './QueuedMessages'
import { WorkCapsule } from './WorkCapsule'
import { BrowserCapsule } from '../browser/BrowserCapsule'
import { fill } from '@shared/fill'
import { unreadable } from '@shared/groups-across'
import { outsideQueue, waitingMessages } from './queued-messages'
import { ChatSidePanel, useSidePanel } from './ChatSidePanel'
import { WindowBarSlots } from '../WindowBar'
import { DetailsPanel } from './DetailsPanel'
import { browserBesideMember, OpenBeside, panelOpener } from './panel-opener'
import { panelKind } from './panel-views'
import { isOwnTab } from '@shared/panel-layout'
import { PanelBarButtons } from './PanelBarButtons'
import { useReading } from './reading'
import { GroupEditorView } from '../bots/GroupEditorView'
import { BotTemplateView } from '../bots/BotTemplateView'
import { BotEditorView } from '../bots/BotEditorView'
import { FormSheet } from '../marketplace/pieces'
import { CallView } from '../call/CallView'
import { ArtifactView } from '../library/ArtifactView'
import { useDoubleEsc } from './double-esc'
import { RewindDialog, type RewindTarget } from './RewindDialog'
import './chat.css'
import './composer.css'
import './chat-controls.css'

/**
 * One endless conversation with a bot or a group chat. Only deliberate messages show here; what a bot does on the way
 * shows in the working line while its turn runs. Replying to a message quotes it in the composer.
 */
export const ChatView = memo(function ChatView({ botId }: { botId: string }) {
  const tr = useTr()
  const store = useStore()
  const bot = store.bots.get(botId) ?? null
  const [replyTo, setReplyTo] = useState<ReplyQuote | null>(null)
  const [rewinding, setRewinding] = useState<RewindTarget | null>(null)
  const cancelReply = useCallback(() => setReplyTo(null), [])
  // A bot's own chat on a computer that rewinds: the user's messages offer going back to them.
  const rewinds = !!bot && !isGroup(bot) && store.hostSupported
  const onRewind = useMemo(() => (rewinds ? (entry: Entry) => setRewinding({ entry, draftKey: botId }) : undefined), [rewinds, botId])
  // Esc twice stops the running turn, as the stop button does.
  useDoubleEsc(!!bot && isWorkingIn(bot, botId) && !store.isOffline, () => store.stop(botId, 'doubleEsc'))
  /** The voice call whose conversation is open (its line's entry id). */
  const [callLine, setCallLine] = useState<string | null>(null)
  const [editingGroup, setEditingGroup] = useState(false)
  const [templateDraft, setTemplateDraft] = useState<BotDraft | null>(null)
  const [calling, setCalling] = useState(false)
  const [callSpeaking, setCallSpeaking] = useState(false)
  const interruptCall = useRef<(() => void) | null>(null)
  const [routineId, setRoutineId] = useState<string | null>(null)
  // A group member's settings, opened from its notice.
  const [editingMember, setEditingMember] = useState<string | null>(null)
  const [routineRequest, setRoutineRequest] = useState(0)
  const root = useRef<HTMLDivElement>(null)
  // Beside the conversation whenever both fit, the conversation narrowing to make room; otherwise it covers it.
  const group = !!bot && isGroup(bot)
  const kind = panelKind(store, bot)
  const panel = useSidePanel(root, botId, kind)
  const { change: changePanel, toggle: toggleDetails, openArtifact, beside: fits, artifact: artifactId } = panel
  // The chat window remounts this per conversation (`key`), so each one opened counts.
  useScreenViewed('chat')

  // Read only while the conversation shows.
  useReading(store, botId, panel.reading)
  const bar = useContext(WindowBarSlots)
  const devServers = devServerSummary(bot?.devServers ?? [])
  // The title's port leads to its row, whichever page the inspector was left on.
  const openFromTitle = useCallback(() => {
    if (devServers.kind !== 'none' && !panel.open) panel.tabs.show('details')
    else toggleDetails()
  }, [devServers.kind, panel.open, panel.tabs, toggleDetails])

  useEffect(
    () =>
      window.codync.app.onCommand((c) => {
        if (c.kind === 'toggleDetails') toggleDetails()
      }),
    [toggleDetails],
  )

  const showDetails = panel.tabs.show
  // A thread, a plan or a conversation between bots opens beside the chat, a group's too.
  const beside = useMemo(() => {
    const opener = panelOpener(store, showDetails, { bot: botId, shared: kind.shared })
    return group ? { ...opener, browser: (author: string, link: string) => browserBesideMember(store, author, link) } : opener
  }, [store, showDetails, kind.shared, botId, group])

  // Which chat a conversation that takes the window belongs to: the bot's own.
  const homeChat = bot?.conversation ? bot.members.find((id) => store.bots.has(id)) : undefined

  const presentRoutine = useCallback((id: string | null) => {
    setRoutineId(id)
    setRoutineRequest((r) => r + 1)
    showDetails('details')
  }, [showDetails])

  // This bot's Agent card is on the Settings tab; a group member's is in its settings.
  const presentAgent = useCallback((id: string) => (id === botId ? showDetails('settings') : setEditingMember(id)), [botId, showDetails])
  // The capsule opens what the bot does.
  const openWork = useCallback(() => showDetails('details'), [showDetails])
  // The chat beside the panel at the card a task that needs the user waits on (the one its row reads).
  const [reveal, setReveal] = useState<Reveal | null>(null)
  const openCard = useCallback((taskId: string) => {
    if (!fits) changePanel({ open: false })
    setReveal({ taskId })
  }, [fits, changePanel])
  const member = editingMember ? store.bots.get(editingMember) : undefined

  const shareBot = !bot || group ? undefined : () => setTemplateDraft(draftOf(bot))
  const details = (
    <DetailsPanel
      key={routineRequest}
      botId={botId}
      panel={panel}
      kind={kind}
      routineId={routineId}
      docked={bar.end !== null}
      editGroup={() => setEditingGroup(true)}
      openArtifact={openArtifact}
      openCard={openCard}
      share={shareBot}
      close={() => changePanel({ open: false })}
    />
  )

  return (
    <div className="chat-view" ref={root}>
      {/* Covered by the maximized panel, it leaves the keyboard's reach too. */}
      <PageFrame className="conversation" inert={panel.covered}
        header={<>
          {/* The window's bar holds the bot, and the panel's toggle with the open panel's own buttons before it; nothing
              while another page covers the conversation. */}
          {bar.end ? createPortal(<PanelBarButtons open={panel.open && !!bot && (!group || panel.layout.some((p) => p.tabs.some(isOwnTab)))} filled={panel.filled} setFilled={panel.setFilled} share={shareBot} split={panel.tabs.split} toggle={toggleDetails} />, bar.end) : null}
          {bar.title ? createPortal(<>
          <Action className={`title-pill ${calling ? 'hidden-by-call' : ''}`} inert={calling} onClick={openFromTitle} aria-label={tr('{name}, view details').replaceAll('{name}', () => (bot ? talkName(bot, store.bots) : tr('Conversation')))} title={tr('View conversation details')}>
            {bot && !bot.conversation ? isGroup(bot) ? <GroupAvatar members={store.members(bot)} size={22} /> : <BotAvatar bot={bot} size={22} /> : null}
            {bot?.conversation ? <ConversationHeader conversation={bot} /> : <Text size="body" weight="medium" tone="text" truncate>{bot?.name ?? ''}</Text>}
            {bot?.ownedBy ? <Text size="body" tone="secondary" truncate>{fill(tr('on {computer}'), { computer: bot.ownedBy.computer })}</Text> : null}
            <DevServerTitle summary={devServers} />
            {/* Grok Bot's hint on hover: the pill opens the details. */}
            <span className="title-pill-chevron">
              <Icon name="chevron.right" size={10} weight="semibold" color="var(--secondary)" />
            </span>
            {store.shownConnection.kind !== 'online' || store.mismatch ? <ConnectionSubtitle /> : null}
          </Action>
          </>, bar.title) : null}
        </>}
        // An update card takes the composer's place, so there's nothing to reply with.
        composer={store.mismatch ? (
          <div className="composer-update-needed">
            <UpdateNeededCard />
          </div>
        ) : artifactId ? null : (
          // The artifact over the chat has its own box (two would both take the voice shortcut).
          <>
            <WorkCapsule botId={botId} open={openWork} />
            <BrowserCapsule id={botId} name={bot?.name ?? ''} />
            <QueuedMessages botId={botId} restoreReply={setReplyTo} />
            <Composer
              botId={botId}
              reply={replyTo}
              cancelReply={cancelReply}
              recallLast={() => store.recallLast(waitingMessages(hidingCalls(store.allEntries(botId)), !!bot && isWorking(bot)).filter((e) => e.kind === 'user').at(-1), { draftKey: botId, restoreReply: setReplyTo })
                || store.recallStopped(bot, { draftKey: botId, restoreReply: setReplyTo })}
              onCall={!calling && bot && !bot.ownedBy ? () => setCalling(true) : null}
              onInterrupt={callSpeaking ? () => interruptCall.current?.() : null}
            />
            {bot?.conversation ? <HeldCaption conversation={bot} home={homeChat ? () => store.setSelection(homeChat) : undefined} /> : null}
          </>
        )}
        over={<>
          {calling ? (
            <div className="call-overlay">
              <CallView botId={botId} onSpeaking={setCallSpeaking} interrupt={interruptCall} onEnd={() => setCalling(false)} />
            </div>
          ) : null}
          {artifactId ? <ArtifactView botId={botId} artifactId={artifactId} kept={panel.artifactKept} close={panel.closeArtifact} /> : null}
        </>}
      >
        <OpenBeside.Provider value={beside}>
          <Transcript botId={botId} reveal={reveal} onReply={store.mismatch ? undefined : setReplyTo} onRewind={onRewind} openRoutine={presentRoutine} openAgent={presentAgent} openArtifact={openArtifact} openCall={setCallLine} />
        </OpenBeside.Provider>
      </PageFrame>
      {panel.frame ? <ChatSidePanel {...panel.frame}>{details}</ChatSidePanel> : null}
      <RewindDialog target={rewinding} onClose={() => setRewinding(null)} />
      <Sheet open={callLine !== null} onClose={() => setCallLine(null)} width={620} height={560}>
        {callLine ? <CallConversationView botId={botId} lineId={callLine} /> : null}
      </Sheet>
      <Sheet open={templateDraft !== null} onClose={() => setTemplateDraft(null)}>
        {templateDraft ? <BotTemplateView draft={templateDraft} /> : null}
      </Sheet>
      <Sheet open={editingGroup} onClose={() => setEditingGroup(false)} width={420} height={560}>
        {bot ? <GroupEditorView group={bot} /> : null}
      </Sheet>
      <FormSheet open={!!member} onClose={() => setEditingMember(null)} width={520} height={680} fixed>
        {member ? <BotEditorView key={member.id} draft={draftOf(member)} /> : null}
      </FormSheet>
    </div>
  )
})

function ConnectionSubtitle() {
  const store = useStore()
  const tr = useTr()
  const connecting = store.shownConnection.kind === 'connecting'
  const symbol = store.connection.kind !== 'online' ? 'wifi.slash' : store.hostRoute === 'relay' ? 'cloud' : store.hostRoute === 'direct' ? 'wifi' : store.hostRoute === 'loopback' ? 'desktopcomputer' : 'network'
  const description = (() => {
    if (store.isWaking) return 'Waking the computer…'
    if (store.isAsleep) return 'Sleeping · wakes when you message'
    switch (store.shownConnection.kind) {
      case 'connecting':
        return 'Connecting'
      case 'computerOffline':
      case 'offline':
        return 'Offline'
      case 'unauthorized':
        return 'No access'
      case 'unpaired':
        return 'Not paired'
    }
    if (store.isCloudUpdating) return 'Updating…'
    if (store.mismatch) return 'Needs update'
    return store.hostRoute === 'relay' ? connectedThrough(store.computer.cloud) : store.hostRoute === 'direct' ? tr('Connected over Wi-Fi or Tailscale') : store.hostRoute === 'loopback' ? tr('Connected locally') : 'Connected'
  })()
  const spoken = tr(description)
  return (
    <>
      <IconSlot width={12} tone="secondary">{connecting ? <Spinner size={12} /> : <Icon name={symbol} size={8} weight="medium" />}</IconSlot>
      <Text size="caption" weight="medium" tone="secondary" truncate="whole" title={`${store.hostName} · ${spoken}`} aria-label={`${store.hostName}, ${spoken}`}>{store.isAsleep ? spoken : tr(store.connectionLabel)}</Text>
    </>
  )
}

/**
 * A chat in the panel: the bot's own beside one of its threads, or a conversation between two bots. Its messages and
 * its message box, with the sheet of a call's conversation and its artifacts. What opens elsewhere (a routine, an agent's
 * settings) waits for the chat itself. `openArtifact`: the chat outside shows the artifact. `home`: from a conversation
 * back to the bot's own chat.
 */
export function SideChat({ botId, openArtifact, home }: { botId: string; openArtifact?: (artifactId: string) => void; home?: () => void }) {
  const store = useStore()
  useScreenViewed('side_chat')
  const bot = store.bots.get(botId)
  const talk = bot?.conversation ? bot : null
  useReading(store, botId, true)
  const [replyTo, setReplyTo] = useState<ReplyQuote | null>(null)
  const [line, setLine] = useState<string | null>(null)
  const [artifactId, setArtifactId] = useState<string | null>(null)
  const nothing = useCallback(() => {}, [])
  return (
    <div className="chat-view side-chat">
      <PageFrame className="conversation"
        header={talk ? <div className="conversation-title"><ConversationHeader conversation={talk} /></div> : null}
        composer={store.mismatch ? (
          <div className="composer-update-needed">
            <UpdateNeededCard />
          </div>
        ) : artifactId ? null : (
          <>
            <QueuedMessages botId={botId} restoreReply={setReplyTo} />
            <Composer botId={botId} reply={replyTo} cancelReply={() => setReplyTo(null)} />
            {talk ? <HeldCaption conversation={talk} home={home} /> : null}
          </>
        )}
        over={artifactId ? <ArtifactView botId={botId} artifactId={artifactId} close={() => setArtifactId(null)} /> : null}
      >
        <Transcript botId={botId} reveal={null} onReply={store.mismatch ? undefined : setReplyTo} openRoutine={nothing} openAgent={nothing} openArtifact={openArtifact ?? setArtifactId} openCall={setLine} />
      </PageFrame>
      <Sheet open={line !== null} onClose={() => setLine(null)} width={620} height={560}>{line ? <CallConversationView botId={botId} lineId={line} /> : null}</Sheet>
    </div>
  )
}

/** Where the chat is brought to: a task's card. */
type Reveal = { taskId: string }

/** The chat's messages: every loaded one (`ChatLog`), without what voice calls carried and what waits for the bot. */
const Transcript = memo(function Transcript({ botId, reveal, onReply, onRewind, openRoutine, openAgent, openArtifact, openCall }: { botId: string; reveal: Reveal | null; onReply?: (quote: ReplyQuote) => void; onRewind?: (entry: Entry) => void; openRoutine: (id: string | null) => void; openAgent: (botId: string) => void; openArtifact: (artifactId: string) => void; openCall: (lineId: string) => void }) {
  const store = useStore()
  const tr = useTr()
  const bot = store.bots.get(botId) ?? null
  const live = !!bot && isWorkingIn(bot, botId) && !store.isOffline
  // Rebuilt only when this chat changes: the store replaces a chat's list on every change.
  const entries = store.allEntries(botId)
  // What voice calls carried shows in each call's conversation, not in the chat; what waits for the bot, in the queue.
  const working = !!bot && isWorking(bot)
  // Routines' run lines unless Show routine runs is off.
  const [routineRuns] = usePref(prefs.routineRuns)
  // What led to each answer, where several bots answer, with Show thinking details on.
  const [details] = usePref(prefs.thinkingDetails)
  const steps = details && !!bot && isGroup(bot)
  const chatOf = useCallback((list: Entry[]) => buildChat(showingRoutineRuns(outsideQueue(hidingCalls(list), working), routineRuns), { steps }), [working, routineRuns, steps])
  // Another computer's group shows only while that one can be read.
  const away = bot?.ownedBy ? unreadable(bot.ownedBy, tr) : null
  const all = useMemo(() => (away ? [] : chatOf(entries)), [chatOf, entries, away])
  const behind = store.needsRead(botId)
  useEffect(() => { if (behind) void store.readGroup(botId) }, [behind, botId])
  const jump = store.conversationJump
  // `reveal`: a task's card loads older pages until the chat has it.
  const [revealed, setRevealed] = useState<{ entryId: string } | null>(null)
  useEffect(() => {
    if (jump?.botId !== botId || !entries.length) return
    let active = true
    void (async () => {
      const found = () => store.allEntries(botId).some((entry) => entry.id === jump.entryId)
      for (let page = 0; active && !found() && page < 5 && store.canLoadOlder(botId); page++) await store.loadOlder(botId)
      if (active && store.conversationJump === jump) {
        if (found()) setRevealed({ entryId: jump.entryId })
        store.jumpToExchange(botId)
      }
    })()
    return () => { active = false }
  }, [jump, botId, !!entries.length])
  useEffect(() => {
    if (!reveal) return
    let current = true
    void (async () => {
      const entryId = (await store.cardOf(botId, reveal.taskId))?.id
      analytics.track({ event: 'needs_you_opened', target: entryId ? 'card' : 'no_card' })
      if (current && entryId) setRevealed({ entryId })
    })()
    return () => {
      current = false
    }
  }, [reveal])
  return (
      <ChatLog
        items={all}
        fresh={() => (away ? [] : chatOf(store.allEntries(botId)))}
        canLoadOlder={!away && store.canLoadOlder(botId)}
        loadOlder={() => store.loadOlder(botId)}
        revealed={revealed}
        intro={!bot || bot.conversation ? null : away ? <AwayCard group={bot} words={away} /> : isGroup(bot) ? <GroupIntroCard group={bot} /> : <IntroCard bot={bot} />}
        row={(item) => <Row item={item} chat={bot} onReply={onReply} onRewind={onRewind} openRoutine={openRoutine} openAgent={openAgent} openArtifact={openArtifact} openCall={openCall} />}
        working={bot ? <WorkingTransition bot={bot} visible={live} entries={entries} /> : null}
      />
  )
})

function Row({ item, chat, onReply, onRewind, openRoutine, openAgent, openArtifact, openCall }: { item: ChatItem; chat: Bot | null; onReply?: (quote: ReplyQuote) => void; onRewind?: (entry: Entry) => void; openRoutine: (id: string | null) => void; openAgent: (botId: string) => void; openArtifact: (artifactId: string) => void; openCall: (lineId: string) => void }) {
  if (item.kind === 'separator') {
    return <TimeSeparator date={item.date} />
  }
  if (item.kind === 'requests') return <div className="chat-row step"><RequestRun entries={item.entries} row={(e) => <ChatRow entry={e} groupStart={false} chat={chat} />} /></div>
  if (item.kind === 'conversation') return <div className="chat-row step"><ConversationCapsule owner={item.entry.botId} entry={item.entry} /></div>
  if (item.kind === 'steps') return <div className="chat-row"><StepsLine steps={item.entries} /></div>
  if (item.kind === 'talks') return <div className="chat-row step"><MoreRounds owner={item.entry.botId} entries={item.entries} /></div>
  const e = item.entry
  if (e.kind === 'notice' && e.data.routineId) return <RoutineNotice entry={e} count={item.kind === 'routineRuns' ? item.entries.length : 1} open={() => openRoutine(e.data.routineId!)} />
  if (e.kind === 'notice' && e.data.createdBotId) return <div className="chat-row notice"><CreatedBotNotice entry={e} botId={e.data.createdBotId} /></div>
  if (e.kind === 'notice' && e.data.call) return <div className="chat-row notice"><CallLineRow entry={e} open={() => openCall(e.id)} /></div>

  return <ChatRow entry={e} groupStart={item.kind === 'entry' && item.groupStart} chat={chat} onReply={onReply} onRewind={onRewind} openAgent={openAgent} openArtifact={openArtifact} />
}

/** In place of the messages of a group whose computer can't be read now: why. */
function AwayCard({ group, words }: { group: Bot; words: string }) {
  const store = useStore()
  return (
    <div className="intro-card">
      <GroupAvatar members={store.members(group)} size={72} animated={false} />
      <Text as="div" size="title2" weight="semibold" tone="text">{group.name}</Text>
      <Text as="div" size="callout" tone="secondary" className="intro-card-hint balanced">{words}</Text>
    </div>
  )
}

/** The start of an empty group chat: who's in it and how the room works. */
function GroupIntroCard({ group }: { group: Bot }) {
  const tr = useTr()
  const store = useStore()
  const members = store.members(group)
  const names = members.map((m) => m.name)
  return (
    <div className="intro-card">
      <GroupAvatar members={members} size={72} />
      <Text as="div" size="title2" weight="semibold" tone="text">{group.name}</Text>
      {group.name !== names.join(', ') ? <Text as="div" size="subheadline" tone="secondary">{names.join(' · ')}</Text> : null}
      {group.description ? <Text as="div" size="subheadline" tone="secondary">{group.description}</Text> : null}
      <Text as="div" size="callout" tone="secondary" className="intro-card-hint balanced">{tr(`The bot that answered last replies. @mention the ones you want, or @all: of several, the last one you mention sums up.`)}</Text>
    </div>
  )
}

function IntroCard({ bot }: { bot: Bot }) {
  const store = useStore()
  const tr = useTr()
  const where = bot.managedWorkspace
    ? `${store.backendName(bot.backend)} · ${tr('Own folder')}`
    : fill(tr('{agent} in {path}'), { agent: store.backendName(bot.backend), path: bot.cwd })
  return (
    <div className="intro-card">
      <BotAvatar bot={bot} size={72} />
      <Text as="div" size="title2" weight="semibold" tone="text">{bot.name}</Text>
      <Text as="div" size="callout" tone="secondary" className="intro-card-path">
        {where}
      </Text>
      {bot.description ? <Text as="div" size="subheadline" tone="secondary">{bot.description}</Text> : null}
      <Text as="div" size="callout" tone="secondary" className="intro-card-hint">{tr(`Tell it what you need. You'll get a notification when it's done or needs you.`)}</Text>
    </div>
  )
}
