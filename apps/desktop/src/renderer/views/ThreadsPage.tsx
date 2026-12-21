import { Action } from '../components/Primitives'
import { useEffect, useRef, useState } from 'react'
import { isGroup } from '@shared/models'
import { agentOf, groupParts, NO_BOT_GROUP, OWN_FOLDER_GROUP, plansFoldKey, statusGroupTitle, taskLine, threadSections, type ThreadGroup, type ThreadRowOf, type WorkTask } from '@shared/work'
import { isPlan } from '@shared/plans'
import { AgentIcon } from '../components/AgentIcon'
import { BotAvatar, NoBotAvatar } from '../components/Avatar'
import { IconButton } from '../components/Controls'
import { AnchoredMenu, useContextMenu, type MenuItem } from '../components/Menu'
import { Icon } from '../components/Icon'
import { HStack } from '../components/Stack'
import { Text } from '../components/Text'
import { prefs, toggled, usePref } from '../lib/prefs'
import { useTr } from '../lib/use-language'
import { openLink, useHeadingMarkReported, useScreenViewed } from '../store/analytics'
import { refKey, sameRef, type BotRef } from '../lib/bot-ref'
import type { RosterItem } from '../store/app-model'
import { StoreContext, useStore } from '../store/context'
import { relativeTime } from './chat/chat-items'
import { foldedGroupMark, threadMark, type ThreadMark } from '../lib/notification-dot'
import { CutInDialog, StopWorkDialog } from './chat/WorkDialogs'
import { ThreadStatusMark } from './chat/ThreadStatusMark'
import { NameDialog, type Naming } from './NameDialog'
import { threadMenuItems } from './thread-menu'
import { FoldChevron, Folding, ListSectionHeading } from './ListSectionHeading'
import { ThreadChat } from './chat/ThreadChat'
import { PullRowMark } from './chat/PullChip'
import { ThreadStart, type ThreadWith } from './chat/ThreadStart'
import './computer-roster.css'
import './threads-page.css'

/** The thread the Threads page shows: a task of a bot's. */
export interface ThreadPick {
  ref: BotRef
  taskId: string
}

const SHOWN_RECENT = 8

/**
 * The Threads page's list, in the shape of a chat app's sidebar (its header's `+` starts a thread): what needs the user, the
 * plan threads (Plans), then
 * the groups the list's options make (`threadsGroup`: the folders threads work in outside their bot's own and the
 * routines' runs, a group per bot in the bot list's order, or one per computer), then the rest, newest first, the last of it on demand.
 * A row is a thread's title and one mark at its end for how it stands; a group's heading folds it, and a bot's has a
 * `+` that starts a thread with it (`start`). A row of a task a thread has or had shows its thread beside the list
 * (`pick`). A row's `…` (shown on hover) and its right-click open its menu (`threadMenuItems`): the thread, its bot's
 * chat (`openChat`), another thread with the bot, renaming it, what its bot's Details does with it, and copying its title
 * or folder.
 */
export function ThreadList({ roster, picked, pick, start, openChat, editBot }: {
  roster: RosterItem[]
  picked: ThreadPick | null
  pick: (thread: ThreadPick) => void
  start: (ref: BotRef | null) => void
  /** Opens a bot's chat on the Bots page. */
  openChat: (ref: BotRef) => void
  /** Opens a bot's settings. */
  editBot: (of: RosterItem) => void
}) {
  const tr = useTr()
  useScreenViewed('all_work')
  const [grouping] = usePref(prefs.threadsGroup)
  const [byActivity] = usePref(prefs.threadsByActivity)
  const [folded, setFolded] = usePref(prefs.foldedThreadSections)
  const [more, setMore] = useState(false)
  // A thread's menu asks before Stop and Cut in, with its bot's dialogs.
  const [asking, setAsking] = useState<{ of: RosterItem; task: WorkTask; kind: 'stop' | 'cutIn' } | null>(null)
  const [naming, setNaming] = useState<Naming | null>(null)
  const { needsYou, groups, byStatus: statusGroups, recent } = threadSections(roster, grouping, (of) => refKey(of.ref), (of) => of.store.hostName, byActivity, (of) => of.store.showsBotThreadStatus)
  // Folded, a heading still says what is new in it, else the highest status its rows show.
  const headingMarks = new Map(groups.filter((g) => folded.includes(g.key)).map((g) => [g.key, foldedGroupMark(g.rows)]))
  const coral = [...headingMarks.values()].find((m) => m?.mark === 'failed')?.from
  // Counted only once its computer's hello says whether bot threads' status shows.
  useHeadingMarkReported(coral?.of.store.hello ? { source: coral.task.origin, botStatus: coral.of.store.showsBotThreadStatus } : null)
  // `planMark`: a plan says so on its row, except under a group's Plans heading.
  const row = ({ of, task, shown }: ThreadRowOf<RosterItem>, label = task.title, planMark = true) => (
    <StoreContext.Provider key={`${refKey(of.ref)}/${task.id}`} value={of.store}>
      <ThreadRow
        flip={`${refKey(of.ref)}/${task.id}`}
        task={task}
        mark={threadMark({ task, shown })}
        agent={agentOf(task, of.bot)}
        label={label}
        plan={planMark && isPlan(task)}
        selected={picked !== null && picked.taskId === task.id && sameRef(picked.ref, of.ref)}
        open={task.thread ? () => pick({ ref: of.ref, taskId: task.id }) : undefined}
        items={() => threadMenuItems(of.bot, task, threadBots([of]).length > 0 || plainStores([of]).length > 0, of.store.hello?.home ?? '', {
          open: () => pick({ ref: of.ref, taskId: task.id }),
          openChat: () => openChat(of.ref),
          startAnother: () => start(of.ref),
          rename: of.store.renamesThreads
            ? () => setNaming({ title: 'Rename thread', name: task.title, save: (title) => of.store.renameWork(of.bot.id, task.id, title) })
            : undefined,
          stop: () => setAsking({ of, task, kind: 'stop' }),
          cutIn: () => setAsking({ of, task, kind: 'cutIn' }),
          switchBack: () => of.store.switchBack(of.bot.id, task.id),
          startAnyway: () => of.store.workStartAnyway(of.bot.id, task.id),
          openSettings: () => editBot(of),
          first: () => of.store.workFirst(of.bot.id, task.id),
          retry: () => of.store.retryWork(of.bot.id, task.id),
          drop: () => of.store.dropWork(of.bot.id, task.id),
          copy: (text) => window.codync.app.copy(text),
          openLink: (url) => openLink(url, 'pull_request'),
        })}
      />
    </StoreContext.Provider>
  )
  // Grouped by status, each heading also counts its threads.
  const byStatus = grouping === 'status'
  const label = (title: string, count?: number) => <HStack gap={5} className="thread-label tw:[padding:14px_10px_4px]">
    <Text size="caption" tone="tertiary" grow>{tr(title)}</Text>
    {count === undefined ? null : <Text size="caption" tone="tertiary" tabular>{count}</Text>}
  </HStack>
  // A group's plans first, apart under a small Plans heading (none without plans), then its threads.
  const groupRows = (group: ThreadGroup<RosterItem>) => {
    const { threads, plans } = groupParts(group.rows)
    const plansKey = plansFoldKey(group)
    const plansFolded = folded.includes(plansKey)
    // Folded, the heading still says what is new in its plans, as a folded group's does.
    const plansMark = plansFolded ? foldedGroupMark(plans) : null
    const line = (r: ThreadRowOf<RosterItem>) => row(r, group.kind === 'routine' ? relativeTime.separator(r.task.createdAt, tr) : r.task.title, false)
    return <>
      {plans.length ? <div className="thread-plans tw:mb-1.5" role="group" aria-label={tr('Plans')}>
        <Action className="thread-plans-toggle tw:flex tw:items-center tw:gap-1 tw:w-full tw:[padding:2px_10px_2px_30px] tw:[background:none] tw:[border:0] tw:cursor-pointer" aria-expanded={!plansFolded} onClick={() => setFolded(toggled(folded, plansKey))}>
          <Text size="caption" tone="tertiary">{tr('Plans')}</Text>
          {plansMark ? <span className="thread-mark tw:flex tw:flex-none"><ThreadStatusMark mark={plansMark.mark} /></span> : null}
          <FoldChevron folded={plansFolded} />
        </Action>
        <Folding folded={plansFolded}><div className="thread-group-rows tw:[&_.thread-row]:pl-7.5">{plans.map(line)}</div></Folding>
      </div> : null}
      {threads.map(line)}
    </>
  }
  const shownRecent = more ? recent : recent.slice(0, SHOWN_RECENT)
  // Older threads: each computer's first page once the list shows, the next as its end scrolls into view.
  const stores = [...new Set(roster.map((r) => r.store))]
  useEffect(() => stores.forEach((s) => s.loadFirstOlderThreads()))
  return (
    <>
      {needsYou.length ? <section aria-label={tr('Needs you')}>{label('Needs you', byStatus ? needsYou.length : undefined)}{needsYou.map((r) => row(r))}</section> : null}
      {statusGroups.map(({ group, rows }) => (
        <section key={group} aria-label={tr(statusGroupTitle(group, 'threads'))}>
          {label(statusGroupTitle(group, 'threads'), rows.length)}
          {rows.map((r) => row(r))}
        </section>
      ))}
      {(['folder', 'routine', 'bot', 'computer'] as const).map((kind) => {
        const mine = groups.filter((g) => g.kind === kind)
        if (!mine.length) return null
        const title = kind === 'folder' ? 'Folders' : kind === 'routine' ? 'Routines' : kind === 'bot' ? 'Bots' : 'Computers'
        return (
          <section key={kind} aria-label={tr(title)}>
            {label(title)}
            {mine.map((group) => {
              const isFolded = folded.includes(group.key)
              const of = group.rows[0]!.of
              // The box of threads without a bot is no bot: its group says so.
              const plain = group.key === NO_BOT_GROUP
              const title = plain || group.key === OWN_FOLDER_GROUP ? tr(group.title) : group.title
              // Its `+` starts a thread with its bot; the No bot group's, which spans computers, with no bot on the first that can.
              const plainOn = plain ? plainStores(roster)[0] : undefined
              const starter = group.kind !== 'bot' ? undefined : plain ? plainOn && { computerId: plainOn.ref.computerId, botId: '' } : threadBots([of])[0]?.ref
              const loud = headingMarks.get(group.key)
              return (
                <div key={group.key} className="thread-group" role="group" aria-label={title}>
                  <ListSectionHeading
                    leading={kind === 'bot' ? (plain ? <NoBotAvatar size={16} /> : <BotAvatar bot={of.bot} size={16} animated={false} />) : <Icon name={({ folder: 'folder', routine: 'clock', computer: 'desktopcomputer' } as const)[kind]} size={12} color="var(--secondary)" />}
                    title={title}
                    mark={loud ? <span className="thread-mark tw:flex tw:flex-none"><ThreadStatusMark mark={loud.mark} /></span> : null}
                    folded={isFolded}
                    onFold={() => setFolded(toggled(folded, group.key))}
                    add={starter ? { title: 'New thread', action: () => start(starter) } : null}
                  />
                  <Folding folded={isFolded}>
                    {/* A routine's runs are told apart by when they started. */}
                    <div className="thread-group-rows tw:[&_.thread-row]:pl-7.5">{groupRows(group)}</div>
                  </Folding>
                </div>
              )
            })}
          </section>
        )
      })}
      {recent.length ? (
        <section aria-label={tr('Recent')}>
          {label('Recent')}
          {shownRecent.map((r) => row(r))}
          {recent.length > shownRecent.length ? (
            <Action className="thread-row tw:w-full tw:min-h-7.5 tw:flex tw:items-center tw:gap-2 tw:py-1 tw:px-2.5 tw:[font-size:var(--text-body)] tw:text-left tw:[border-radius:var(--radius-s)] tw:[transition:background-color_var(--hover)] tw:[&:hover:not(:disabled)]:bg-field tw:[&.selected]:[background:var(--roster-selected)] thread-more tw:absolute tw:[top:50%] tw:right-1 tw:[translate:0_-50%] tw:opacity-0 tw:[transition:opacity_var(--hover)] tw:focus-visible:opacity-100" onClick={() => setMore(true)}>
              <Text tone="tertiary">{tr('Show more')}</Text>
            </Action>
          ) : null}
        </section>
      ) : null}
      {recent.length > shownRecent.length ? null : <ListEnd reached={() => stores.forEach((s) => s.loadOlderThreads())} />}
      {asking ? (
        <StoreContext.Provider value={asking.of.store}>
          <StopWorkDialog botId={asking.of.bot.id} taskId={asking.kind === 'stop' ? asking.task.id : null} onClose={() => setAsking(null)} />
          <CutInDialog bot={asking.of.bot} task={asking.kind === 'cutIn' ? asking.task : null} onClose={() => setAsking(null)} />
        </StoreContext.Provider>
      ) : null}
      <NameDialog naming={naming} placeholder="Thread name" limit={(typed) => typed}
        clean={(typed) => (typed.trim() && typed.trim() !== naming?.name ? typed.trim() : null)} onClose={() => setNaming(null)} />
    </>
  )
}

/** The list's end: `reached` while it is in view (watched again on each render, so a page that leaves it in view asks for the next). */
function ListEnd({ reached }: { reached: () => void }) {
  const end = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const seen = new IntersectionObserver((at) => at.some((e) => e.isIntersecting) && reached())
    if (end.current) seen.observe(end.current)
    return () => seen.disconnect()
  }, [reached])
  return <div ref={end} aria-hidden />
}

/** One thread of the list: the coding agent it runs on (↪ while on a fallback), a clipboard on a plan outside a group's Plans heading, its title (a routine's run: when it started), its pull request
 * (a click opens it) and its one mark (`threadMark`: for a thread the user started, its notification dot too; none
 * for one a bot started unless its computer shows bot threads' status), whose
 * place a `…` takes while the row is hovered; the `…` and a right-click open its menu. */
function ThreadRow({ flip, task, mark, agent, label, plan, selected, open, items }: { flip: string; task: WorkTask; mark: ThreadMark; agent: string | null; label: string; plan: boolean; selected: boolean; open?: () => void; items: () => MenuItem[] }) {
  const tr = useTr()
  const store = useStore()
  const context = useContextMenu()
  const moreRef = useRef<HTMLButtonElement>(null)
  const [more, setMore] = useState(false)
  const Open = open ? 'button' : 'div'
  return (
    <div className={`thread-item tw:relative tw:[&:hover_.thread-more]:opacity-100 tw:[&.menu-open_.thread-more]:opacity-100 tw:[&:hover_.thread-mark]:[visibility:hidden] tw:[&.menu-open_.thread-mark]:[visibility:hidden] tw:[&:hover_.thread-row]:pr-8 tw:[&.menu-open_.thread-row]:pr-8 tw:[&.menu-open_.thread-row]:bg-field ${more || context.open ? 'menu-open' : ''}`} data-flip={flip} onContextMenu={context.onContextMenu}>
      <Open className={`thread-row tw:w-full tw:min-h-7.5 tw:flex tw:items-center tw:gap-2 tw:py-1 tw:px-2.5 tw:[font-size:var(--text-body)] tw:text-left tw:[border-radius:var(--radius-s)] tw:[transition:background-color_var(--hover)] tw:[&:hover:not(:disabled)]:bg-field tw:[&.selected]:[background:var(--roster-selected)] ${selected ? 'selected' : ''}`} data-thread-row={task.title} data-work-status={task.status} onClick={open} title={task.title}>
        <span className="thread-agent tw:flex tw:flex-none tw:w-3.5">{agent ? <AgentIcon registry={store.agentRegistry(agent)} size={14} /> : null}</span>
        {task.fallback ? <span className="thread-fallback tw:flex tw:flex-none fade-in"><Icon name="arrow.turn.down.right" size={9} color="var(--secondary)" title={tr('On a fallback')} /></span> : null}
        {plan ? <Icon name="list.bullet.clipboard" size={11} color="var(--secondary)" title={tr('Plan')} /> : null}
        <Text tone="text" truncate grow>{label}</Text>
        {task.pr ? <PullRowMark pr={task.pr} /> : null}
        <span className="thread-mark tw:flex tw:flex-none"><ThreadStatusMark mark={mark} /></span>
      </Open>
      <IconButton
        className="thread-more tw:absolute tw:[top:50%] tw:right-1 tw:[translate:0_-50%] tw:opacity-0 tw:[transition:opacity_var(--hover)] tw:focus-visible:opacity-100"
        title={tr('More actions for {name}').replaceAll('{name}', () => task.title)}
        icon="ellipsis"
        size={24}
        buttonRef={moreRef}
        menuOpen={more}
        disabled={store.isOffline}
        onClick={() => setMore(true)}
      />
      <AnchoredMenu open={more} onClose={() => setMore(false)} anchor={moreRef} items={items} />
      <AnchoredMenu open={context.open} onClose={context.close} point={context.point} items={items} />
    </div>
  )
}

/** The bots a thread can start with: on a computer that is connected and starts threads; never a group, nor the box
 * of threads without a bot. */
export const threadBots = (roster: RosterItem[]) => roster.filter((r) => !isGroup(r.bot) && !r.bot.plain && r.store.startsThreads && !r.store.isOffline)

/** Whether a thread can start at all: with a bot, or on a computer that starts one without. */
export const canStartThread = (roster: RosterItem[]) => threadBots(roster).length > 0 || plainStores(roster).length > 0

/** The connected computers of `roster` where a thread may start without a bot, one item each. */
const plainStores = (roster: RosterItem[]) =>
  roster.filter((r, at) => r.store.startsThreadsWithoutBot && !r.store.isOffline && roster.findIndex((o) => o.ref.computerId === r.ref.computerId) === at)

/**
 * Beside the list: the thread picked there, in the chat's form (`ThreadChat`); one that still waits for a place says
 * so. With none picked,
 * or one whose task left its bot's box, the page a new thread starts from (`NewThread`, with the bot `starting`
 * names, else no bot where the computer allows it, else the lead bot), or the page's mark where no bot can start one.
 */
export function ThreadDetail({ roster, picked, pick, starting, start, openChat }: {
  roster: RosterItem[]
  picked: ThreadPick | null
  pick: (thread: ThreadPick) => void
  starting: BotRef | null
  start: (ref: BotRef) => void
  /** Opens a bot's chat: where its panel's cards and entries are shown. */
  openChat: (ref: BotRef) => void
}) {
  const tr = useTr()
  const of = picked ? roster.find((r) => sameRef(r.ref, picked.ref)) : undefined
  const task = picked ? of?.bot.work.find((i) => i.id === picked.taskId) : undefined
  if (of && task?.thread) {
    return (
      <StoreContext.Provider value={of.store}>
        <ThreadChat key={`${refKey(of.ref)}/${task.id}`} bot={of.bot} task={task} openChat={() => openChat(of.ref)} keepsPanel />
      </StoreContext.Provider>
    )
  }
  if (task) {
    return (
      <div className="empty-detail tw:h-full tw:p-8 tw:flex tw:flex-col tw:items-center tw:justify-center tw:gap-3.5">
        <div className="detail-drag tw:absolute tw:top-0 tw:left-0 tw:right-0 tw:h-13.5 drag" />
        <Text as="div" size="headline" tone="text" className="empty-detail-message tw:max-w-105 tw:text-center">{task.title}</Text>
        <Text as="div" size="callout" tone="secondary">{taskLine(task, tr)}</Text>
      </div>
    )
  }
  const bots = threadBots(roster)
  // A thread starts with the bot `starting` names; otherwise (the header's +, or `botId` '' or the box of threads
  // without a bot) with none, on its computer where it can, else the first computer that can.
  const plainOn = plainStores(roster)
  const chosen = bots.find((r) => sameRef(r.ref, starting))
  const plain = chosen ? undefined : plainOn.find((r) => r.ref.computerId === starting?.computerId) ?? plainOn[0]
  const first: ThreadWith | undefined = chosen
    ?? (plain ? { ref: { computerId: plain.ref.computerId, botId: '' }, store: plain.store, bot: null } : bots.find((r) => r.bot.lead) ?? bots[0])
  if (!first) {
    return (
      <div className="empty-detail tw:h-full tw:p-8 tw:flex tw:flex-col tw:items-center tw:justify-center tw:gap-3.5">
        <div className="detail-drag tw:absolute tw:top-0 tw:left-0 tw:right-0 tw:h-13.5 drag" />
        <Icon name="checklist" size={34} color="var(--tertiary)" />
      </div>
    )
  }
  return (
    <StoreContext.Provider value={first.store}>
      <ThreadStart
        key={refKey(first.ref)}
        bots={bots}
        computers={plainOn}
        of={first}
        choose={(ref, none) => start(none ? { computerId: ref.computerId, botId: '' } : ref)}
        started={(ref, taskId) => pick({ ref, taskId })}
      />
    </StoreContext.Provider>
  )
}
