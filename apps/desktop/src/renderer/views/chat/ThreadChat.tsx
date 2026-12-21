import { Action } from '../../components/Primitives'
import { useContext, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { draftOf, type Bot, type BotDraft } from '@shared/models'
import { isTold } from '@shared/threads'
import { agentOf, groupLine, startedByLine, isLive, phaseWords, readOnlyReason, workStatusWord, type WorkTask } from '@shared/work'
import { isPlan } from '@shared/plans'
import { AgentIcon } from '../../components/AgentIcon'
import { BotAvatar } from '../../components/Avatar'
import { IconButton, Spinner } from '../../components/Controls'
import { Sheet } from '../../components/Overlay'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useScreenViewed } from '../../store/analytics'
import type { ThreadRef } from '../../store/bot-store'
import { useStore } from '../../store/context'
import { BotTemplateView } from '../bots/BotTemplateView'
import { InThread } from './CommandText'
import { ArtifactView } from '../library/ArtifactView'
import { WindowBarSlots } from '../WindowBar'
import { closeView, multiView, PANEL_VIEWS, showView, type PanelPane as Pane } from '@shared/panel-layout'
import { buildChat, type ChatItem } from './chat-items'
import { ChatSidePanel, useSidePanel } from './ChatSidePanel'
import { SideChat } from './ChatView'
import { ConversationCapsule } from './ConversationCapsule'
import { DetailsPanel, OpenConversation, OpenPanelPlan, showPanelView } from './DetailsPanel'
import { ChatLog, useDockHeight } from './ChatLog'
import { BackgroundCapsule } from './BackgroundCapsule'
import { AgentBubble, ChatRow, TimeSeparator } from './ChatRows'
import { Composer } from './Composer'
import { PanelBarButtons } from './PanelBarButtons'
import { useReading } from './reading'
import { closeTerminal } from './TerminalTab'
import { MultiTab, multiTabViews, PanelPane } from './PanelPane'
import { RequestRun } from './PermissionCard'
import { ThreadRunOptions } from './RunOptions'
import { workingSteps } from './trace-turns'
import { StopWorkDialog } from './WorkDialogs'
import { useDoubleEsc } from './double-esc'
import { rewindable } from '@shared/rewind'
import { RewindDialog, type RewindTarget } from './RewindDialog'
import { WORK_MARK, WorkDot } from './WorkMark'
import { Timer } from './WorkingIndicator'
import { WorkingTransition } from './WorkingTransition'
import { WhereCopy } from './WorkWhere'
import { UsageRing } from './UsageRing'
import { PullChip } from './PullChip'
import { useThreadPr } from './use-thread-pr'
import { Folded, Mine, ThreadReadFailed, Told, ToldQuote, useThreadEntries } from './WorkThreadTranscript'
import { PLAN_VIEW, PlanPanel } from './PlanPanel'
import { PlanLines } from './PlanLines'
import { PlanNotice } from './PlanNotice'
import { lastQueued } from './queued-messages'
import { OpenBot, OpenThread } from '../NavRail'
import { Icon } from '../../components/Icon'
import './chat.css'
import './composer.css'
import './chat-controls.css'
import './thread-chat.css'
import './details-panel.css'

/** What the panel of a thread without a bot can show: a web page and a terminal in its folder (a bot's thread shows its
 * bot's whole panel). */
const THREAD_VIEWS = PANEL_VIEWS.filter((v) => v.id === 'browser' || v.id === 'terminal')
/** A plan thread without a bot's panel: its plan too. */
const PLAN_THREAD_VIEWS = [PLAN_VIEW, ...THREAD_VIEWS]

/**
 * A thread as the window shows it, in the chat's own form: its messages as the chat's bubbles, what its task put in
 * the bot's chat (a card to answer, a file, an artifact) as the chat's own rows, the working line with the turn's
 * steps, what its agent runs in the background in a capsule over the box, and the chat's message box, which writes to the thread, with the agent it runs on and where it works in the box's
 * row. Its title, status and the panel's toggle are in the window's bar (as a tab of a bot's panel, with no bar, the
 * status sits on top and the tab names it); the panel beside it is its bot's own (Details, Computer, Library, Memory, Settings, Browser, Terminal in the thread's
 * folder, Side chat with the bot, its other threads), a thread without a bot's a Browser and a Terminal; what the panel shows in the chat opens the bot's chat; where it works sits over the box. A routine's run or another bot's request says it is read only.
 * A plan thread (`plans.ts`) also has its plan: a Plan tab of the panel, opened beside it once a plan exists, which the
 * header's `v3` button and each `Plan saved` row open; its read-only line and links sit under the title (`PlanLines`),
 * and its start card is the chat's choice card, answered here. `keepsPanel`: the window's own thread, whose panel comes
 * back as it was left; shown inside another panel it starts closed.
 */
export function ThreadChat({ bot, task, openChat, keepsPanel = false }: { bot: Bot; task: WorkTask; openChat: () => void; keepsPanel?: boolean }) {
  const tr = useTr()
  const store = useStore()
  const threadId = task.thread ?? ''
  const thread = useMemo<ThreadRef>(() => ({ botId: bot.id, taskId: task.id }), [bot.id, task.id])
  useScreenViewed('thread', threadId)
  useEffect(() => store.watchThread(threadId), [store, threadId])
  const pr = useThreadPr(bot, task)
  const { entries, told, rest, fetched, failed, error, retry } = useThreadEntries(thread, task)
  const chatOf = () => buildChat(told ? [told, ...rest] : rest)
  const all = useMemo(chatOf, [told, rest])
  const steps = useMemo(() => workingSteps(entries), [entries])
  const live = isLive(task) && !store.isOffline
  // The bot as the working line reads it, with the thread's own activity and time.
  const working = useMemo<Bot>(
    () => ({ ...bot, status: task.status === 'needsYou' ? 'needsYou' : 'working', activity: phaseWords(task) ?? task.activity, startedAt: task.startedAt ?? undefined }),
    [bot, task.status, task.activity, task.phase, task.awaiting, task.startedAt],
  )
  // The card it waits on is the bot's chat's, maybe further back than the pages loaded: read back to it.
  useEffect(() => {
    if (task.status === 'needsYou') void store.cardOf(bot.id, task.id).catch((e: unknown) => store.setError(e instanceof Error ? e.message : String(e)))
  }, [store, bot.id, task.id, task.status])
  const threadDraftKey = `${bot.id}/thread/${task.id}`
  const view = useRef<HTMLDivElement>(null)
  const panel = useSidePanel(view, keepsPanel ? threadDraftKey : null)
  const { pane, change: changePanel, openArtifact, artifact: artifactId } = panel
  const setPane = (next: Pane) => changePanel({ pane: next })
  // Its terminals end when the thread leaves the window, and their tabs with them; its other tabs stay for next time.
  const left = useRef(pane)
  useEffect(() => { left.current = pane }, [pane])
  useEffect(() => () => {
    const terminals = left.current.tabs.filter((tab) => multiView(tab) === 'terminal')
    if (!terminals.length) return
    for (const tab of terminals) closeTerminal(store.client, tab)
    changePanel({ pane: terminals.reduce((p, tab) => closeView([p], 0, tab)[0] ?? p, left.current) })
  }, [store, changePanel])
  const [templateDraft, setTemplateDraft] = useState<BotDraft | null>(null)
  // On screen, the thread is read: its row's dot goes on every device. Not while its panel covers it.
  useReading(store, threadId, panel.reading)
  const [stopping, setStopping] = useState(false)
  const [rewinding, setRewinding] = useState<RewindTarget | null>(null)
  // The user's messages to a thread they can write to offer going back to them, on a computer that rewinds.
  const rewinds = task.talk && store.hostSupported
  // Esc twice stops the thread's task, as its stop button does (the double press is the confirmation).
  useDoubleEsc(live, () => store.stopWork(bot.id, task.id, 'doubleEsc'))
  const bar = useContext(WindowBarSlots)
  const root = useRef<HTMLDivElement>(null)
  const dock = useRef<HTMLDivElement>(null)
  useDockHeight(root, dock)
  const readOnly = readOnlyReason(task, store.routineRunsTalk)
  const plan = isPlan(task)
  // The plan's version the Plan tab shows: null for the latest.
  const [planVersion, setPlanVersion] = useState<number | null>(null)
  // Shown as a tab of a bot's panel, the thread opens its plan as a tab of that panel, which has no Plan view of its own.
  const openPanelPlan = useContext(OpenPanelPlan)
  const openPlan = (version: number | null) => {
    if (openPanelPlan) {
      openPanelPlan(task.id, version)
      return
    }
    setPlanVersion(version)
    changePanel({ open: true, planShown: true })
    if (bot.plain) setPane(showView([pane], PLAN_VIEW.id)[0] ?? pane)
    else showPanelView('plan')
  }
  // Once a plan exists the panel opens on it beside the thread, once: after that it is as the user left it.
  const hasPlan = plan && !!task.planDoc && bar.end !== null
  useEffect(() => {
    if (hasPlan && !panel.planShown) openPlan(null)
  }, [hasPlan])
  const openThread = useContext(OpenThread)
  const openTask = openThread ? (taskId: string) => openThread({ computerId: store.computer.id, botId: bot.id }, taskId) : undefined

  // A conversation with another bot opens as a tab of the bot's panel: the one the thread is in, else its own.
  const inPanel = useContext(OpenConversation)
  const openBot = useContext(OpenBot)
  const openConversation = (id: string) => {
    if (bot.plain) openBot?.({ computerId: store.computer.id, botId: id })
    else inPanel(id)
    if (!openPanelPlan) changePanel({ open: true })
  }

  // A failure the bot's settings fix (a fallback to add, its sandbox) opens them in the panel it shows in.
  const openAgent = bot.plain ? undefined : () => {
    showPanelView('settings')
    if (!openPanelPlan) changePanel({ open: true })
  }

  const row = (it: ChatItem) => {
    if (it.kind === 'separator') return <TimeSeparator date={it.date} />
    if (it.kind === 'requests') return <div className="chat-row tw:pt-1 tw:[&.group-start]:pt-3 tw:[&.notice]:pt-2.5 group-start"><RequestRun entries={it.entries} row={(e) => <ChatRow entry={e} groupStart={false} chat={bot} />} /></div>
    if (it.kind === 'conversation') {
      return <div className="chat-row tw:pt-1 tw:[&.group-start]:pt-3 tw:[&.notice]:pt-2.5 notice"><OpenConversation.Provider value={openConversation}><ConversationCapsule botId={bot.id} entries={it.entries} /></OpenConversation.Provider></div>
    }
    const e = it.entry
    const start = it.kind === 'entry' && it.groupStart
    const cls = start ? 'chat-row group-start' : 'chat-row'
    // What the thread put in the bot's chat is that chat's entry, answered and opened here as there.
    if (e.botId === bot.id) return <ChatRow entry={e} groupStart={start} chat={bot} openAgent={openAgent} openArtifact={openArtifact} />
    if (e.id === told?.id) return <div className="chat-row tw:pt-1 tw:[&.group-start]:pt-3 tw:[&.notice]:pt-2.5 group-start"><Told entry={e} /></div>
    // What the host told it later (a new brief) reads as a quote, not as something the user typed.
    if (isTold(e)) return <ToldQuote entry={e} />
    if (e.data.planDoc) {
      const version = e.data.planDoc.version
      return <div className="chat-row tw:pt-1 tw:[&.group-start]:pt-3 tw:[&.notice]:pt-2.5 notice"><PlanNotice icon="doc.text" text={e.data.text ?? ''} open={() => openPlan(version === task.planDoc?.version ? null : version)} /></div>
    }
    if (e.data.planWork?.length) {
      const [first] = e.data.planWork
      return <div className="chat-row tw:pt-1 tw:[&.group-start]:pt-3 tw:[&.notice]:pt-2.5 notice"><PlanNotice icon="arrow.triangle.branch" text={e.data.text ?? ''} open={first && openTask ? () => openTask(first) : undefined} /></div>
    }
    if (e.kind === 'user') {
      return (
        <VStack align="flex-end" gap={4} className={cls}>
          {/* A plan opened from the chat: the chat's messages it opened with, folded above its topic. */}
          {e.data.planContext ? <div className="work-thread-from-chat tw:self-stretch"><Folded label="From the chat" text={e.data.planContext} /></div> : null}
          <div className="message tw:flex tw:flex-col tw:w-full tw:[&.user]:items-end tw:[&.user]:pl-14 tw:[&.agent]:items-start tw:[&.user_.message-body]:items-end tw:[&.user_.message-body]:ml-22 tw:[&.user_.message-body]:[max-width:calc(100%_-_88px)] tw:[&.agent_.message-body]:items-start tw:[&.agent_.message-body]:[max-width:var(--agent-bubble-max)] tw:[&.agent_.message-body]:mr-22 tw:[&_>_.thread-line]:[padding:3px_2px_0] user"><div className="message-body tw:relative tw:flex tw:flex-col tw:gap-1 tw:min-w-0 tw:max-w-full tw:[&:hover_.work-thread-mine-actions]:opacity-100 tw:[&:hover_.work-thread-mine-actions]:pointer-events-auto"><Mine entry={e} thread={thread} draftKey={threadDraftKey} rewind={rewinds && rewindable(e) ? () => setRewinding({ entry: e, thread, draftKey: threadDraftKey }) : undefined} /></div></div>
        </VStack>
      )
    }
    if (e.kind === 'agent') return <VStack align="flex-start" gap={4} className={cls}><AgentBubble entry={e} plain openArtifact={openArtifact} /></VStack>
    return <ChatRow entry={e} groupStart={start} chat={bot} openAgent={openAgent} />
  }

  const ownFolder = bot.managedWorkspace && !task.worktree && task.folder === bot.cwd
  const agent = agentOf(task, bot) ?? bot.backend
  const fromGroup = groupLine(task, tr, !!(task.group && store.bots.get(task.group.id)?.conversation))
  // What the thread is (its state, since when, who started it) leads; what a click reaches (its pull request, the plan
  // usage ring, the plan) ends the row, as at the phones' top right.
  const lead = <>
    <WorkDot mark={WORK_MARK[task.status]} />
    <Text size="body" tone="secondary">{tr(workStatusWord(task.status))}</Text>
    {task.startedAt !== null ? <Timer since={task.startedAt} until={task.endedAt ?? undefined} /> : null}
    {startedByLine(task, tr) ? <Text size="caption" tone="tertiary">{startedByLine(task, tr)}</Text> : null}
    {fromGroup ? <Text size="caption" tone="tertiary">{fromGroup}</Text> : null}
  </>
  const trail = <>
    {pr ? <PullChip pr={pr} /> : null}
    {task.plan ? <UsageRing bot={bot} task={task} plan={task.plan} /> : null}
    {plan && task.planDoc ? (
      <Action className="thread-option tw:[flex:0_1_auto] tw:min-w-0 tw:flex tw:items-center tw:gap-1.5 tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-secondary tw:[transition:background-color_var(--hover)] tw:[&_>_:not(.truncate)]:flex-none" title={tr('Plan')} aria-label={tr('Plan')} onClick={() => openPlan(null)}>
        <Icon name="doc.text" size={11} />
        <Text size="caption" tone="secondary" tabular>{`v${task.planDoc.version}`}</Text>
      </Action>
    ) : null}
  </>
  const planPanel = plan ? <PlanPanel botId={bot.id} task={task} version={planVersion} pick={setPlanVersion} /> : null
  return (
    <InThread.Provider value>
    <div className="chat-view tw:relative tw:flex tw:h-full tw:overflow-hidden thread-chat tw:[&_.task-line]:hidden tw:[&_.work-thread-mine]:max-w-full tw:[&_.work-thread-read-only]:pt-1" data-work-thread={task.id} ref={view}>
      {/* Covered by the panel, it leaves the keyboard's reach too. */}
      <div className="conversation tw:flex-1 tw:min-w-0 tw:h-full tw:relative tw:flex tw:flex-col tw:bg-background" ref={root} inert={panel.covered}>
        <div className="top-chrome tw:absolute tw:top-0 tw:left-0 tw:right-0 tw:z-5 tw:[padding:10px_16px_14px] tw:grid tw:[place-items:center] tw:pointer-events-none tw:[&_>_*]:[grid-area:1_/_1] tw:[&_>_.thread-plan-lines]:relative tw:[&_>_.thread-plan-lines]:[grid-area:2_/_1] tw:[&_>_.thread-plan-lines]:[max-width:min(100%,_520px)] tw:[&_>_.thread-plan-lines]:pointer-events-auto">
          <div className="scroll-edge top top-fade tw:absolute tw:[inset:0_0_-32px]" />
          {bar.title ? createPortal(<>
            <div className="title-pill tw:pointer-events-auto tw:relative tw:flex tw:flex-col tw:items-center tw:gap-0.5 tw:[padding:7px_13px_7px_9px] tw:[background:var(--chrome-fill)] tw:rounded-full tw:[box-shadow:var(--shadow-m)] tw:[max-width:60%] tw:[transition:opacity_var(--layout),_transform_var(--layout)] tw:[&:hover_.title-pill-chevron]:[width:calc(10px_*_var(--scale))] tw:[&:hover_.title-pill-chevron]:ml-0 tw:[&:hover_.title-pill-chevron]:opacity-100 tw:[&.hidden-by-call]:opacity-0 tw:[&.hidden-by-call]:[transform:translateY(-8px)]" title={task.title}>
              <HStack as="span" gap={7} className="thread-title tw:min-w-0">
                {bot.plain ? <AgentIcon registry={store.agentRegistry(agent)} size={18} /> : <BotAvatar bot={bot} size={22} animated={false} />}
                <Text size="body" weight="medium" tone="text" truncate>{task.title}</Text>
              </HStack>
            </div>
            <HStack as="span" gap={6} className="window-bar-status tw:flex-none tw:py-0 tw:px-2">{lead}{trail}</HStack>
          </>, bar.title) : (
            <HStack gap={6} className="thread-chat-status tw:relative tw:[justify-self:stretch] tw:min-w-0 tw:[&_>_*]:pointer-events-auto tw:[&_>_.spacer]:pointer-events-none">
              {lead}
              <Spacer />
              {trail}
            </HStack>
          )}
          <PlanLines task={task} work={bot.work} open={openTask} />
          {/* The bot's chat's buttons, in its order; a thread without a bot has no template and one pane, so only Maximize. */}
          {bar.end ? createPortal(<PanelBarButtons
            open={panel.open}
            filled={panel.filled}
            setFilled={panel.setFilled}
            share={bot.plain ? undefined : () => setTemplateDraft(draftOf(bot))}
            toggle={panel.toggle}
          />, bar.end) : null}
        </div>
        <ChatLog
          items={all}
          fresh={chatOf}
          canLoadOlder={false}
          loadOlder={async () => false}
          intro={failed ? null : fetched ? <Text as="div" size="footnote" tone="tertiary" className="work-thread-note tw:text-center tw:py-4 tw:px-0">{tr('Nothing yet.')}</Text> : <div className="work-thread-note tw:text-center tw:py-4 tw:px-0" aria-label={tr('Loading')}><Spinner /></div>}
          row={row}
          working={<>
            {failed ? <ThreadReadFailed error={error} retry={retry} /> : null}
            <WorkingTransition bot={working} visible={live} steps={steps} />
          </>}
        />
        <div className="composer-dock tw:absolute tw:left-0 tw:right-0 tw:bottom-0 tw:z-4 tw:flex-none" ref={dock}>
          <div className="scroll-edge bottom composer-fade tw:absolute tw:[z-index:-1] tw:left-0 tw:right-0 tw:[top:-32px] tw:bottom-0" />
          {artifactId ? null : (
            <>
              <BackgroundCapsule task={task} />
              {task.talk ? (
                <Composer
                  botId={bot.id}
                  thread={{
                    // ponytail: a draft left for a task that is gone stays saved until then; drop it with the task if they pile up.
                    draftKey: threadDraftKey,
                    placeholder: tr('Message this thread'),
                    working: isLive(task),
                    files: task.talkFiles,
                    send: (text, files) => store.sendToThread(thread, threadId, text, { files }),
                    stop: () => setStopping(true),
                    recallLast: () => store.recallLast(lastQueued(entries), { thread, draftKey: threadDraftKey }),
                    // The agent and model it runs on, then where it works; the bot's own folder goes without saying, as in the list.
                    controls: <>
                      <ThreadRunOptions botId={bot.id} task={task} agent={agent} />
                      {ownFolder ? null : <WhereCopy task={task} />}
                    </>,
                  }}
                />
              ) : readOnly ? (
                // It can't be written to, but a run under way can still be stopped.
                <HStack gap={8} justify="center" className="work-thread-read-only tw:flex-none tw:[padding:10px_16px_14px] tw:text-center">
                  <Text size="caption" tone="tertiary">{tr(readOnly)}</Text>
                  {isLive(task) ? <IconButton title="Stop" icon="stop.fill" size={24} disabled={store.isOffline} onClick={() => setStopping(true)} /> : null}
                </HStack>
              ) : null}
            </>
          )}
        </div>
        {artifactId ? <ArtifactView botId={bot.id} artifactId={artifactId} kept={panel.artifactKept} close={panel.closeArtifact} /> : null}
      </div>
      {panel.frame ? <ChatSidePanel {...panel.frame}>
        {bot.plain ? <div className="details-panel tw:relative tw:h-full tw:bg-background tw:[container:details_/_size]"><div className="details-page tw:absolute tw:inset-0"><div className="details-panes tw:absolute tw:inset-0 tw:flex tw:flex-col">
          <PanelPane
            pane={pane}
            views={[...(plan ? PLAN_THREAD_VIEWS : THREAD_VIEWS), ...multiTabViews(pane.tabs, THREAD_VIEWS, tr)]}
            first
            flush={pane.shown !== null && pane.shown !== PLAN_VIEW.id}
            show={(id) => setPane(showView([pane], id)[0] ?? pane)}
            close={(id) => {
              closeTerminal(store.client, id)
              setPane(closeView([pane], 0, id)[0] ?? pane)
            }}
            choose={() => setPane({ ...pane, shown: null })}
          >
            {pane.shown === PLAN_VIEW.id ? planPanel : pane.shown ? <MultiTab bot={bot} thread={threadId} tab={pane.shown} /> : null}
          </PanelPane>
        </div></div></div> : (
          <DetailsPanel
            botId={bot.id}
            routineId={null}
            docked={bar.end !== null}
            thread={task}
            sideChat={<SideChat botId={bot.id} openArtifact={openArtifact} />}
            plan={plan ? planPanel : undefined}
            editGroup={() => {}}
            openArtifact={openArtifact}
            openCard={openChat}
            share={() => setTemplateDraft(draftOf(bot))}
            close={() => changePanel({ open: false })}
          />
        )}
      </ChatSidePanel> : null}
      <Sheet open={templateDraft !== null} onClose={() => setTemplateDraft(null)}>
        {templateDraft ? <BotTemplateView draft={templateDraft} /> : null}
      </Sheet>
      <StopWorkDialog botId={bot.id} taskId={stopping ? task.id : null} onClose={() => setStopping(false)} />
      <RewindDialog target={rewinding} onClose={() => setRewinding(null)} />
    </div>
    </InThread.Provider>
  )
}
