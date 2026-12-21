import { Action } from '../../components/Primitives'
import { memo, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { draftOf, isGroup, isWorking, isWorkingIn, type Bot, type BotDraft, type Entry, type ReplyQuote } from '@shared/models'
import { BotAvatar, GroupAvatar } from '../../components/Avatar'
import { IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Sheet } from '../../components/Overlay'
import { HStack, IconSlot } from '../../components/Stack'
import { Text } from '../../components/Text'
import { prefs, usePref } from '../../lib/prefs'
import { connectedThrough } from '../../lib/relay-copy'
import { useTr } from '../../lib/use-language'
import { analytics, useScreenViewed } from '../../store/analytics'
import { useStore } from '../../store/context'
import { UpdateNeededCard } from '../UpdateNeededCard'
import { buildChat, showingRoutineRuns, type ChatItem } from './chat-items'
import { ChatLog, useDockHeight } from './ChatLog'
import { ConversationCapsule, ConversationHeader, HeldCaption } from './ConversationCapsule'
import { CallConversationView, CallLineRow } from '../call/CallRows'
import { hidingCalls } from '@shared/calls'
import { devServerSummary } from '@shared/dev-servers'
import { ChatRow, TimeSeparator } from './ChatRows'
import { RequestRun } from './PermissionCard'
import { DevServerTitle } from './DevServersSection'
import { WorkingTransition } from './WorkingTransition'
import { RoutineNotice } from './RoutineNotice'
import { Composer } from './Composer'
import { QueuedMessages } from './QueuedMessages'
import { WorkCapsule } from './WorkCapsule'
import { fill } from '@shared/fill'
import { outsideQueue, waitingMessages } from './queued-messages'
import { ChatSidePanel, useSidePanel } from './ChatSidePanel'
import { WindowBarSlots } from '../WindowBar'
import { DetailsPanel, OpenConversation, OpenPanelThread, panelThreads, showPanelView, type DetailsTab } from './DetailsPanel'
import { conversationTab, threadTab } from '@shared/panel-layout'
import { PanelBarButtons } from './PanelBarButtons'
import { TraceView } from './TraceView'
import { workingSteps } from './trace-turns'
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
 * One endless conversation with a bot or a group chat. Only deliberate messages show here; tool
 * calls and thinking live in the "Full conversation" sheet. Replying to a message quotes it in the composer.
 */
export const ChatView = memo(function ChatView({ botId }: { botId: string }) {
  const tr = useTr()
  const store = useStore()
  const bot = store.bots.get(botId) ?? null
  const [showTrace, setShowTrace] = useState(false)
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
  const dock = useRef<HTMLDivElement>(null)
  // Beside the conversation whenever both fit, the conversation narrowing to make room; otherwise it covers it.
  const panel = useSidePanel(root, botId)
  const { change: changePanel, toggle: toggleDetails, openArtifact, beside, artifact: artifactId } = panel
  // The chat window remounts this per conversation (`key`), so each one opened counts.
  useScreenViewed('chat')

  useDockHeight(root, dock)

  // Read only while the conversation shows.
  useReading(store, botId, panel.reading)
  const bar = useContext(WindowBarSlots)
  const devServers = devServerSummary(bot?.devServers ?? [])
  // The title's port leads to its row, whichever page the inspector was left on.
  const openFromTitle = useCallback(() => {
    if (devServers.kind !== 'none') showPanelView('details')
    toggleDetails()
  }, [devServers.kind, toggleDetails])

  useEffect(
    () =>
      window.codync.app.onCommand((c) => {
        if (c.kind === 'toggleDetails') toggleDetails()
      }),
    [toggleDetails],
  )

  const openTrace = useCallback(() => setShowTrace(true), [])

  const showDetails = useCallback((tab: DetailsTab) => {
    showPanelView(tab)
    changePanel({ open: true })
  }, [changePanel])
  // A thread of this bot's (a `Planning · …` notice's) opens as a tab of the panel, beside the conversation.
  const openPanelThread = useCallback((taskId: string) => {
    const found = panelThreads(store.bots.get(botId)).some((t) => t.id === taskId)
    if (found) showDetails(threadTab(taskId))
    return found
  }, [store, botId, showDetails])

  // A conversation between bots opens beside the chat; a group has no panel tabs, so there it takes the window.
  const group = !!bot && isGroup(bot)
  const openConversation = useCallback((id: string) => (group ? store.setSelection(id) : showDetails(conversationTab(id))), [group, store, showDetails])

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
    if (!beside) changePanel({ open: false })
    setReveal({ taskId })
  }, [beside, changePanel])
  const member = editingMember ? store.bots.get(editingMember) : undefined

  const shareBot = () => {
    if (bot) setTemplateDraft(draftOf(bot))
  }
  const details = (
    <DetailsPanel
      key={routineRequest}
      botId={botId}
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
    <div className="chat-view tw:relative tw:flex tw:h-full tw:overflow-hidden" ref={root}>
      {/* Covered by the maximized panel, it leaves the keyboard's reach too. */}
      <div className="conversation tw:flex-1 tw:min-w-0 tw:h-full tw:relative tw:flex tw:flex-col tw:bg-background" inert={panel.covered}>
        <div className="top-chrome tw:absolute tw:top-0 tw:left-0 tw:right-0 tw:z-5 tw:[padding:10px_16px_14px] tw:grid tw:[place-items:center] tw:pointer-events-none tw:[&_>_*]:[grid-area:1_/_1] tw:[&_>_.thread-plan-lines]:relative tw:[&_>_.thread-plan-lines]:[grid-area:2_/_1] tw:[&_>_.thread-plan-lines]:[max-width:min(100%,_520px)] tw:[&_>_.thread-plan-lines]:pointer-events-auto">
          <div className="scroll-edge top top-fade tw:absolute tw:[inset:0_0_-32px]" />
          {/* The window's bar holds the bot, what runs it, and the panel's toggle with the open panel's own buttons
              before it; nothing while another page covers the conversation. */}
          {bar.end ? createPortal(<><IconButton title="Full conversation" icon="list.bullet" onClick={openTrace} /><PanelBarButtons open={panel.open && !!bot && !isGroup(bot)} filled={panel.filled} setFilled={panel.setFilled} share={shareBot} toggle={toggleDetails} /></>, bar.end) : null}
          {bar.title ? createPortal(<>
          <Action className={`title-pill tw:pointer-events-auto tw:relative tw:flex tw:flex-col tw:items-center tw:gap-0.5 tw:[padding:7px_13px_7px_9px] tw:[background:var(--chrome-fill)] tw:rounded-full tw:[box-shadow:var(--shadow-m)] tw:[max-width:60%] tw:[transition:opacity_var(--layout),_transform_var(--layout)] tw:[&:hover_.title-pill-chevron]:[width:calc(10px_*_var(--scale))] tw:[&:hover_.title-pill-chevron]:ml-0 tw:[&:hover_.title-pill-chevron]:opacity-100 tw:[&.hidden-by-call]:opacity-0 tw:[&.hidden-by-call]:[transform:translateY(-8px)] ${calling ? 'hidden-by-call' : ''}`} inert={calling} onClick={openFromTitle} aria-label={tr('{name}, view details').replaceAll('{name}', () => bot?.name ?? tr('Conversation'))} title={tr('View conversation details')}>
            <HStack as="span" gap={7}>
              {bot && !bot.conversation ? isGroup(bot) ? <GroupAvatar members={store.members(bot)} size={22} /> : <BotAvatar bot={bot} size={22} /> : null}
              {bot?.conversation ? <ConversationHeader conversation={bot} /> : <Text size="body" weight="medium" tone="text" truncate>{bot?.name ?? ''}</Text>}
              <DevServerTitle summary={devServers} />
              {/* Grok Bot's hint on hover: the pill opens the details. */}
              <span className="title-pill-chevron tw:flex tw:w-0 tw:[margin-left:-7px] tw:overflow-hidden tw:opacity-0 tw:[transition:width_var(--hover),_margin_var(--hover),_opacity_var(--hover)]">
                <Icon name="chevron.right" size={10} weight="semibold" color="var(--secondary)" />
              </span>
            </HStack>
            {store.shownConnection.kind !== 'online' || store.mismatch ? <ConnectionSubtitle /> : null}
          </Action>
          </>, bar.title) : null}
        </div>
        {/* An update card takes the composer's place, so there's nothing to reply with. */}
        <OpenConversation.Provider value={openConversation}>
          <OpenPanelThread.Provider value={openPanelThread}>
            <Transcript botId={botId} reveal={reveal} onReply={store.mismatch ? undefined : setReplyTo} onRewind={onRewind} openRoutine={presentRoutine} openAgent={presentAgent} openArtifact={openArtifact} openCall={setCallLine} />
          </OpenPanelThread.Provider>
        </OpenConversation.Provider>
        <div className="composer-dock tw:absolute tw:left-0 tw:right-0 tw:bottom-0 tw:z-4 tw:flex-none" ref={dock}>
          <div className="scroll-edge bottom composer-fade tw:absolute tw:[z-index:-1] tw:left-0 tw:right-0 tw:[top:-32px] tw:bottom-0" />
          {store.mismatch ? (
            <div className="composer-update-needed tw:[padding:0_16px_8px]">
              <UpdateNeededCard />
            </div>
          ) : artifactId ? null : (
            // The artifact over the chat has its own box (two would both take the voice shortcut).
            <>
              <WorkCapsule botId={botId} open={openWork} />
              <QueuedMessages botId={botId} restoreReply={setReplyTo} />
              <Composer
                botId={botId}
                reply={replyTo}
                cancelReply={cancelReply}
                recallLast={() => store.recallLast(waitingMessages(hidingCalls(store.allEntries(botId)), !!bot && isWorking(bot)).at(-1), { draftKey: botId, restoreReply: setReplyTo })
                  || store.recallStopped(bot, { draftKey: botId, restoreReply: setReplyTo })}
                onCall={!calling && bot ? () => setCalling(true) : null}
                onInterrupt={callSpeaking ? () => interruptCall.current?.() : null}
              />
              {bot?.conversation ? <HeldCaption conversation={bot} home={homeChat ? () => store.setSelection(homeChat) : undefined} /> : null}
            </>
          )}
        </div>
        {calling ? (
          <div className="call-overlay tw:absolute tw:top-4 tw:left-0 tw:right-0 tw:z-6 tw:flex tw:justify-center">
            <CallView botId={botId} onSpeaking={setCallSpeaking} interrupt={interruptCall} onEnd={() => setCalling(false)} />
          </div>
        ) : null}
        {artifactId ? <ArtifactView botId={botId} artifactId={artifactId} kept={panel.artifactKept} close={panel.closeArtifact} /> : null}
      </div>
      {panel.frame ? <ChatSidePanel {...panel.frame}>{details}</ChatSidePanel> : null}
      <RewindDialog target={rewinding} onClose={() => setRewinding(null)} />
      <Sheet open={callLine !== null} onClose={() => setCallLine(null)} width={620} height={560}>
        {callLine ? <CallConversationView botId={botId} lineId={callLine} /> : null}
      </Sheet>
      <Sheet open={showTrace} onClose={() => setShowTrace(false)} width={620} height={560}>
        <TraceView botId={botId} />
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
    <HStack as="span" gap={6} className="title-pill-subtitle tw:text-secondary" title={`${store.hostName} · ${spoken}`} aria-label={`${store.hostName}, ${spoken}`}>
      <IconSlot width={12}>{connecting ? <Spinner size={12} /> : <Icon name={symbol} size={8} weight="medium" />}</IconSlot>
      <Text size="caption" weight="medium" truncate>{store.isAsleep ? spoken : store.connectionLabel}</Text>
    </HStack>
  )
}

/**
 * A chat in the panel: the bot's own beside one of its threads, or a conversation between two bots. Its messages and
 * its message box, with its sheets (Full conversation, a call's conversation) and its artifacts. What opens elsewhere
 * (a routine, an agent's settings) waits for the chat itself. `openArtifact`: the chat outside shows the artifact. `home`: from a
 * conversation back to the bot's own chat.
 */
export function SideChat({ botId, openArtifact, home }: { botId: string; openArtifact?: (artifactId: string) => void; home?: () => void }) {
  const store = useStore()
  const root = useRef<HTMLDivElement>(null)
  const dock = useRef<HTMLDivElement>(null)
  useDockHeight(root, dock)
  useScreenViewed('side_chat')
  const bot = store.bots.get(botId)
  const talk = bot?.conversation ? bot : null
  useReading(store, botId, true)
  const [replyTo, setReplyTo] = useState<ReplyQuote | null>(null)
  const [trace, setTrace] = useState(false)
  const [line, setLine] = useState<string | null>(null)
  const [artifactId, setArtifactId] = useState<string | null>(null)
  const nothing = useCallback(() => {}, [])
  return (
    <div className="chat-view tw:relative tw:flex tw:h-full tw:overflow-hidden side-chat">
      <div className="conversation tw:flex-1 tw:min-w-0 tw:h-full tw:relative tw:flex tw:flex-col tw:bg-background" ref={root}>
        <div className="conversation-title tw:flex tw:justify-center tw:py-2 tw:px-3.5">{talk ? <ConversationHeader conversation={talk} /> : null}<IconButton title="Full conversation" icon="list.bullet" onClick={() => setTrace(true)} /></div>
        <Transcript botId={botId} reveal={null} onReply={store.mismatch ? undefined : setReplyTo} openRoutine={nothing} openAgent={nothing} openArtifact={openArtifact ?? setArtifactId} openCall={setLine} />
        <div className="composer-dock tw:absolute tw:left-0 tw:right-0 tw:bottom-0 tw:z-4 tw:flex-none" ref={dock}>
          <div className="scroll-edge bottom composer-fade tw:absolute tw:[z-index:-1] tw:left-0 tw:right-0 tw:[top:-32px] tw:bottom-0" />
          {store.mismatch ? (
            <div className="composer-update-needed tw:[padding:0_16px_8px]">
              <UpdateNeededCard />
            </div>
          ) : artifactId ? null : (
            <>
              <QueuedMessages botId={botId} restoreReply={setReplyTo} />
              <Composer botId={botId} reply={replyTo} cancelReply={() => setReplyTo(null)} />
              {talk ? <HeldCaption conversation={talk} home={home} /> : null}
            </>
          )}
        </div>
        {artifactId ? <ArtifactView botId={botId} artifactId={artifactId} close={() => setArtifactId(null)} /> : null}
      </div>
      <Sheet open={trace} onClose={() => setTrace(false)} width={620} height={560}><TraceView botId={botId} /></Sheet>
      <Sheet open={line !== null} onClose={() => setLine(null)} width={620} height={560}>{line ? <CallConversationView botId={botId} lineId={line} /> : null}</Sheet>
    </div>
  )
}

/** Where the chat is brought to: a task's card. */
type Reveal = { taskId: string }

/** The chat's messages: every loaded one (`ChatLog`), without what voice calls carried and what waits for the bot. */
const Transcript = memo(function Transcript({ botId, reveal, onReply, onRewind, openRoutine, openAgent, openArtifact, openCall }: { botId: string; reveal: Reveal | null; onReply?: (quote: ReplyQuote) => void; onRewind?: (entry: Entry) => void; openRoutine: (id: string | null) => void; openAgent: (botId: string) => void; openArtifact: (artifactId: string) => void; openCall: (lineId: string) => void }) {
  const store = useStore()
  const bot = store.bots.get(botId) ?? null
  const live = !!bot && isWorkingIn(bot, botId) && !store.isOffline
  // Rebuilt only when this chat changes: the store replaces a chat's list on every change.
  const entries = store.allEntries(botId)
  // What voice calls carried shows in each call's conversation, not in the chat; what waits for the bot, in the queue.
  const working = !!bot && isWorking(bot)
  // Routines' run lines unless Show routine runs is off.
  const [routineRuns] = usePref(prefs.routineRuns)
  const chatOf = useCallback((list: Entry[]) => buildChat(showingRoutineRuns(outsideQueue(hidingCalls(list), working), routineRuns)), [working, routineRuns])
  const all = useMemo(() => chatOf(entries), [chatOf, entries])
  const steps = useMemo(() => workingSteps(entries), [entries])
  // `reveal`: a task's card loads older pages until the chat has it.
  const [revealed, setRevealed] = useState<{ entryId: string } | null>(null)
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
      fresh={() => chatOf(store.allEntries(botId))}
      canLoadOlder={store.canLoadOlder(botId)}
      loadOlder={() => store.loadOlder(botId)}
      revealed={revealed}
      intro={!bot || bot.conversation ? null : isGroup(bot) ? <GroupIntroCard group={bot} /> : <IntroCard bot={bot} />}
      row={(item) => <Row item={item} chat={bot} onReply={onReply} onRewind={onRewind} openRoutine={openRoutine} openAgent={openAgent} openArtifact={openArtifact} openCall={openCall} />}
      working={bot ? <WorkingTransition bot={bot} visible={live} steps={steps} /> : null}
    />
  )
})

function Row({ item, chat, onReply, onRewind, openRoutine, openAgent, openArtifact, openCall }: { item: ChatItem; chat: Bot | null; onReply?: (quote: ReplyQuote) => void; onRewind?: (entry: Entry) => void; openRoutine: (id: string | null) => void; openAgent: (botId: string) => void; openArtifact: (artifactId: string) => void; openCall: (lineId: string) => void }) {
  if (item.kind === 'separator') {
    return <TimeSeparator date={item.date} />
  }
  if (item.kind === 'requests') return <div className="chat-row tw:pt-1 tw:[&.group-start]:pt-3 tw:[&.notice]:pt-2.5 group-start"><RequestRun entries={item.entries} row={(e) => <ChatRow entry={e} groupStart={false} chat={chat} />} /></div>
  if (item.kind === 'conversation') return <div className="chat-row tw:pt-1 tw:[&.group-start]:pt-3 tw:[&.notice]:pt-2.5 notice"><ConversationCapsule botId={item.entry.botId} entries={item.entries} /></div>
  const e = item.entry
  if (e.kind === 'notice' && e.data.routineId) return <RoutineNotice entry={e} count={item.kind === 'routineRuns' ? item.count : 1} open={() => openRoutine(e.data.routineId!)} />
  if (e.kind === 'notice' && e.data.call) return <div className="chat-row tw:pt-1 tw:[&.group-start]:pt-3 tw:[&.notice]:pt-2.5 notice"><CallLineRow entry={e} open={() => openCall(e.id)} /></div>

  return <ChatRow entry={e} groupStart={item.kind === 'entry' && item.groupStart} chat={chat} onReply={onReply} onRewind={onRewind} openAgent={openAgent} openArtifact={openArtifact} />
}

/** The start of an empty group chat: who's in it and how the room works. */
function GroupIntroCard({ group }: { group: Bot }) {
  const tr = useTr()
  const store = useStore()
  const members = store.members(group)
  const names = members.map((m) => m.name)
  return (
    <div className="intro-card tw:flex tw:flex-col tw:items-center tw:gap-3.5 tw:max-w-110 tw:my-0 tw:mx-auto tw:py-0 tw:px-6 tw:text-center">
      <GroupAvatar members={members} size={72} />
      <Text as="div" size="title2" weight="semibold" tone="text">{group.name}</Text>
      {group.name !== names.join(', ') ? <Text as="div" size="subheadline" tone="secondary">{names.join(' · ')}</Text> : null}
      {group.description ? <Text as="div" size="subheadline" tone="secondary">{group.description}</Text> : null}
      <Text as="div" size="callout" tone="secondary" className="intro-card-hint tw:pt-1 tw:[line-height:1.5] tw:[&.balanced]:max-w-90 tw:[&.balanced]:[text-wrap:balance] balanced">{tr(`Everyone answers in turn. @mention a bot to ask just that one.`)}</Text>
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
    <div className="intro-card tw:flex tw:flex-col tw:items-center tw:gap-3.5 tw:max-w-110 tw:my-0 tw:mx-auto tw:py-0 tw:px-6 tw:text-center">
      <BotAvatar bot={bot} size={72} />
      <Text as="div" size="title2" weight="semibold" tone="text">{bot.name}</Text>
      <Text as="div" size="callout" tone="secondary" className="intro-card-path tw:wrap-anywhere">
        {where}
      </Text>
      {bot.description ? <Text as="div" size="subheadline" tone="secondary">{bot.description}</Text> : null}
      <Text as="div" size="callout" tone="secondary" className="intro-card-hint tw:pt-1 tw:[line-height:1.5] tw:[&.balanced]:max-w-90 tw:[&.balanced]:[text-wrap:balance]">{tr(`Tell it what you need. You'll get a notification when it's done or needs you.`)}</Text>
    </div>
  )
}
