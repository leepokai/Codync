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
import { PageFrame } from '../../components/PageFrame'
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
import { multiView } from '@shared/panel-layout'
import { buildChat, type ChatItem } from './chat-items'
import { ChatSidePanel, useSidePanel } from './ChatSidePanel'
import { SideChat } from './ChatView'
import { ConversationCapsule, MoreRounds } from './ConversationCapsule'
import { DetailsPanel } from './DetailsPanel'
import { OpenBeside, panelOpener } from './panel-opener'
import { panelKind } from './panel-views'
import { ChatLog } from './ChatLog'
import { BackgroundCapsule } from './BackgroundCapsule'
import { BrowserCapsule } from '../browser/BrowserCapsule'
import { AgentBubble, ChatRow, TimeSeparator } from './ChatRows'
import { Composer } from './Composer'
import { PanelBarButtons } from './PanelBarButtons'
import { useReading } from './reading'
import { closeTerminal } from './TerminalTab'
import { RequestRun } from './PermissionCard'
import { ThreadRunOptions } from './RunOptions'
import { StopWorkDialog } from './WorkDialogs'
import { TaskWordsSheet } from './TaskWordsSheet'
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
import { Icon } from '../../components/Icon'
import './chat.css'
import './composer.css'
import './chat-controls.css'
import './thread-chat.css'
import './details-panel.css'

/**
 * A thread as the window shows it, in the chat's own form: its messages as the chat's bubbles, what its task put in
 * the bot's chat (a card to answer, a file, an artifact) as the chat's own rows, the working line with the turn's
 * steps, what its agent runs in the background in a capsule over the box, and the chat's message box, which writes to the thread, with the agent it runs on and where it works in the box's
 * row. Its title, status and the panel's toggle are in the window's bar (as a tab of a bot's panel, with no bar, the
 * status sits on top and the tab names it); the panel beside it is its bot's own (Details, Computer, Library, Memory, Settings, Browser, Terminal in the thread's
 * folder, Side chat with the bot, its other threads), a thread without a bot's a Browser and a Terminal; a thread or a conversation named in it opens as a tab there; what the panel shows in the chat opens the bot's chat; where it works sits over the box. A routine's run or another bot's request says it is read only.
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
  const inThread = useMemo(() => ({ thread, threadId }), [thread, threadId])
  useScreenViewed('thread', threadId)
  useEffect(() => store.watchThread(threadId), [store, threadId])
  const pr = useThreadPr(bot, task)
  const { entries, told, rest, fetched, failed, error, retry } = useThreadEntries(thread, task)
  const chatOf = () => buildChat(told ? [told, ...rest] : rest)
  const all = useMemo(chatOf, [told, rest])
  const live = isLive(task) && !store.isOffline
  // The bot as the working line reads it, with the thread's own activity and how long that has run.
  const working = useMemo<Bot>(
    () => ({ ...bot, status: task.status === 'needsYou' ? 'needsYou' : 'working', activity: phaseWords(task) ?? task.activity, startedAt: task.activeSince }),
    [bot, task.status, task.activity, task.phase, task.awaiting, task.activeSince],
  )
  // The card it waits on is the bot's chat's, maybe further back than the pages loaded: read back to it.
  useEffect(() => {
    if (task.status === 'needsYou') void store.cardOf(bot.id, task.id).catch((e: unknown) => store.setError(e instanceof Error ? e.message : String(e)))
  }, [store, bot.id, task.id, task.status, task.card?.id])
  const threadDraftKey = `${bot.id}/thread/${task.id}`
  const view = useRef<HTMLDivElement>(null)
  const kind = panelKind(store, bot, task)
  const panel = useSidePanel(view, keepsPanel ? threadDraftKey : null, kind)
  const { change: changePanel, openArtifact, artifact: artifactId, layout, tabs } = panel
  // Its terminals end when the thread leaves the window, and their tabs with them; its other tabs stay for next time.
  const { plain } = bot
  useEffect(() => () => {
    if (!plain) return
    const terminals = tabs.read().flatMap((p) => p.tabs).filter((tab) => multiView(tab) === 'terminal')
    for (const tab of terminals) {
      closeTerminal(store.client, tab)
      tabs.close(tab, 0)
    }
  }, [store, tabs, plain])
  const [templateDraft, setTemplateDraft] = useState<BotDraft | null>(null)
  // On screen, the thread is read: its row's dot goes on every device. Not while its panel covers it.
  useReading(store, threadId, panel.reading)
  const [stopping, setStopping] = useState(false)
  const [readingWords, setReadingWords] = useState(false)
  const [rewinding, setRewinding] = useState<RewindTarget | null>(null)
  // The user's messages to a thread they can write to offer going back to them, on a computer that rewinds.
  const rewinds = task.talk && store.hostSupported
  // Esc twice stops the thread's task, as its stop button does (the double press is the confirmation).
  useDoubleEsc(live, () => store.stopWork(bot.id, task.id, 'doubleEsc'))
  const bar = useContext(WindowBarSlots)
  const readOnly = readOnlyReason(task, store.routineRunsTalk)
  const plan = isPlan(task)
  // The plan's version the Plan tab shows: null for the latest.
  const [planVersion, setPlanVersion] = useState<number | null>(null)
  // What it names opens in the panel it is a tab of (its plan too), else in its own.
  const outer = useContext(OpenBeside)
  const own = useMemo(() => panelOpener(store, tabs.show, { bot: bot.id, shared: kind.shared }), [store, tabs, kind.shared, bot.id])
  const beside = outer ?? own
  const openPlan = (version: number | null) => {
    if (outer?.plan) {
      outer.plan(task.id, version)
      return
    }
    setPlanVersion(version)
    changePanel({ planShown: true })
    tabs.show(PLAN_VIEW.id)
  }
  // Once a plan exists the panel opens on it beside the thread, once: after that it is as the user left it.
  const hasPlan = plan && !!task.planDoc && bar.end !== null
  useEffect(() => {
    if (hasPlan && !panel.planShown) openPlan(null)
  }, [hasPlan])
  const openTask = (taskId: string) => void beside.thread(bot.id, taskId)
  // A failure the bot's settings fix (a fallback to add, its sandbox) opens them in the panel it shows in.
  const openAgent = beside.settings(bot.id)

  const row = (it: ChatItem) => {
    if (it.kind === 'separator') return <TimeSeparator date={it.date} />
    if (it.kind === 'requests') return <div className="chat-row step"><RequestRun entries={it.entries} row={(e) => <ChatRow entry={e} groupStart={false} chat={bot} />} /></div>
    if (it.kind === 'conversation') return <div className="chat-row step"><ConversationCapsule owner={bot.id} entry={it.entry} /></div>
    if (it.kind === 'talks') return <div className="chat-row step"><MoreRounds owner={bot.id} entries={it.entries} /></div>
    const e = it.entry
    const start = it.kind === 'entry' && it.groupStart
    const cls = start ? 'chat-row group-start' : 'chat-row'
    // What the thread put in the bot's chat is that chat's entry, answered and opened here as there.
    if (e.botId === bot.id) return <ChatRow entry={e} groupStart={start} chat={bot} openAgent={openAgent} openArtifact={openArtifact} />
    if (e.id === told?.id) return <div className="chat-row group-start"><Told entry={e} /></div>
    // What the host told it later (a new brief) reads as a quote, not as something the user typed.
    if (isTold(e)) return <ToldQuote entry={e} />
    if (e.data.planDoc) {
      const version = e.data.planDoc.version
      return <div className="chat-row notice"><PlanNotice icon="doc.text" text={tr(e.data.text ?? '')} open={() => openPlan(version === task.planDoc?.version ? null : version)} /></div>
    }
    if (e.data.planWork?.length) {
      const [first] = e.data.planWork
      return <div className="chat-row notice"><PlanNotice icon="arrow.triangle.branch" text={tr(e.data.text ?? '')} open={first ? () => openTask(first) : undefined} /></div>
    }
    if (e.kind === 'user') {
      return (
        <VStack align="flex-end" gap={4} className={cls}>
          {/* A plan opened from the chat: the chat's messages it opened with, folded above its topic. */}
          {e.data.planContext ? <div className="work-thread-from-chat"><Folded label="From the chat" text={e.data.planContext} /></div> : null}
          <div className="message user"><div className="message-body"><Mine entry={e} thread={thread} draftKey={threadDraftKey} rewind={rewinds && rewindable(e) ? () => setRewinding({ entry: e, thread, draftKey: threadDraftKey }) : undefined} /></div></div>
        </VStack>
      )
    }
    if (e.kind === 'agent') return <VStack align="flex-start" gap={4} className={cls}><AgentBubble entry={e} plain openArtifact={openArtifact} /></VStack>
    return <ChatRow entry={e} groupStart={start} chat={bot} openAgent={openAgent} />
  }

  const ownFolder = bot.managedWorkspace && !task.worktree && task.folder === bot.cwd
  const agent = agentOf(task, bot) ?? bot.backend
  // Who started it: an outside app, or the group or conversation a bot was answering in.
  const origin = [startedByLine(task, tr), groupLine(task, tr, !!(task.group && store.bots.get(task.group.id)?.conversation))].filter((line) => line !== null)
  // What the thread is (its state, since when, who started it) leads; what a click reaches (its pull request, the plan
  // usage ring, the plan) ends the row, as at the phones' top right.
  const lead = <>
    <WorkDot mark={WORK_MARK[task.status]} />
    <Text size="body" tone="secondary">{tr(workStatusWord(task.status))}</Text>
    {task.startedAt !== null ? <Timer since={task.startedAt} until={task.endedAt ?? undefined} /> : null}
    {origin.map((line) => <Text key={line} size="caption" tone="tertiary" truncate="first">{line}</Text>)}
  </>
  const trail = <>
    {pr ? <PullChip pr={pr} /> : null}
    {task.plan ? <UsageRing bot={bot} task={task} plan={task.plan} /> : null}
    {plan && task.planDoc ? (
      <Action className="thread-option" title={tr('Plan')} aria-label={tr('Plan')} onClick={() => openPlan(null)}>
        <Icon name="doc.text" size={11} />
        <Text size="caption" tone="secondary" tabular>{`v${task.planDoc.version}`}</Text>
      </Action>
    ) : null}
  </>
  const planPanel = plan ? <PlanPanel botId={bot.id} task={task} version={planVersion} pick={setPlanVersion} /> : null
  return (
    <InThread.Provider value={inThread}>
    <OpenBeside.Provider value={beside}>
    <div className="chat-view thread-chat" data-work-thread={task.id} ref={view}>
      {/* Covered by the panel, it leaves the keyboard's reach too. */}
      <PageFrame className="conversation" inert={panel.covered}
        header={<>
          {bar.title ? createPortal(<>
            <Action className="title-pill" aria-label={tr('{name}, view details').replaceAll('{name}', () => task.title)} title={[task.title, ...origin].join('\n')} onClick={() => setReadingWords(true)}>
              {bot.plain ? <AgentIcon registry={store.agentRegistry(agent)} size={18} /> : <BotAvatar bot={bot} size={22} animated={false} />}
              <Text size="body" weight="medium" tone="text" truncate>{task.title}</Text>
              <span className="title-pill-chevron">
                <Icon name="chevron.right" size={10} weight="semibold" color="var(--secondary)" />
              </span>
            </Action>
            <span className="window-bar-status">{lead}{trail}</span>
          </>, bar.title) : (
            <HStack gap={6} className="thread-chat-status">
              {lead}
              <IconButton title="Details" icon="info.circle" size={24} onClick={() => setReadingWords(true)} />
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
            split={tabs.split}
            toggle={panel.toggle}
          />, bar.end) : null}
        </>}
        composer={artifactId ? null : (
          <>
            <BackgroundCapsule task={task} />
            <BrowserCapsule id={threadId} name={bot.name} />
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
              <HStack gap={8} justify="center" className="work-thread-read-only">
                <Text size="caption" tone="tertiary">{tr(readOnly)}</Text>
                {isLive(task) ? <IconButton title="Stop" icon="stop.fill" size={24} disabled={store.isOffline} onClick={() => setStopping(true)} /> : null}
              </HStack>
            ) : null}
          </>
        )}
        over={artifactId ? <ArtifactView botId={bot.id} artifactId={artifactId} kept={panel.artifactKept} close={panel.closeArtifact} /> : null}
      >
        <ChatLog
          items={all}
          fresh={chatOf}
          canLoadOlder={false}
          loadOlder={async () => false}
          intro={failed ? null : fetched ? <Text as="div" size="footnote" tone="tertiary" className="work-thread-note">{tr('Nothing yet.')}</Text> : <div className="work-thread-note" aria-label={tr('Loading')}><Spinner /></div>}
          row={row}
          working={<>
            {failed ? <ThreadReadFailed error={error} retry={retry} /> : null}
            <WorkingTransition bot={working} visible={live} entries={entries} />
          </>}
        />
      </PageFrame>
      {/* The side panel holds the bot's own chat (Side chat, a conversation tab): no thread's rows, so no thread's sends. */}
      {panel.frame ? <InThread.Provider value={null}><ChatSidePanel {...panel.frame}>
        <DetailsPanel
          botId={bot.id}
          panel={{ layout, tabs }}
          kind={kind}
          routineId={null}
          docked={bar.end !== null}
          thread={task}
          sideChat={<SideChat botId={bot.id} openArtifact={openArtifact} />}
          plan={plan ? planPanel : undefined}
          editGroup={() => {}}
          openArtifact={openArtifact}
          openCard={openChat}
          share={bot.plain ? undefined : () => setTemplateDraft(draftOf(bot))}
          close={() => changePanel({ open: false })}
        />
      </ChatSidePanel></InThread.Provider> : null}
      <Sheet open={templateDraft !== null} onClose={() => setTemplateDraft(null)}>
        {templateDraft ? <BotTemplateView draft={templateDraft} /> : null}
      </Sheet>
      <StopWorkDialog botId={bot.id} taskId={stopping ? task.id : null} onClose={() => setStopping(false)} />
      <TaskWordsSheet bot={bot} task={readingWords ? task : null} onClose={() => setReadingWords(false)} />
      <RewindDialog target={rewinding} onClose={() => setRewinding(null)} />
    </div>
    </OpenBeside.Provider>
    </InThread.Provider>
  )
}
