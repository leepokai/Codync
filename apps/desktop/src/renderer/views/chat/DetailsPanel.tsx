import { Action } from '../../components/Primitives'
import { closeView, conversationTab, isConversationTab, isPlanTab, isThreadTab, multiView, PANEL_VIEWS, panelLayout, planTab, showChooser, showView, threadTab, toggleSplit, type ConversationTab, type PanelView, type ThreadTab } from '@shared/panel-layout'
import { isGroup, isWorking, type Bot } from '@shared/models'
import type { WorkTask } from '@shared/work'
import { createContext, useState, type ReactNode } from 'react'
import { AgentIcon } from '../../components/AgentIcon'
import { BotAvatar, GroupAvatar } from '../../components/Avatar'
import { IconButton } from '../../components/Controls'
import { analytics, useScreenViewed } from '../../store/analytics'
import { LeadAgentBadge } from '../../components/LeadAgentBadge'
import { Icon } from '../../components/Icon'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { BotSettingsPanel } from '../bots/BotEditorView'
import { MemoryCard } from '../bots/MemoryView'
import { RoutinesView } from '../routines/RoutinesView'
import { LibraryView } from '../library/LibraryView'
import { DevServersSection } from './DevServersSection'
import { closeTerminal } from './TerminalTab'
import { ComputerTab } from './ComputerTab'
import { MultiTab, multiTabViews, PanelPane, type PaneView } from './PanelPane'
import { ThreadChat } from './ThreadChat'
import { SideChat } from './ChatView'
import { PLAN_VIEW, PlanPanel } from './PlanPanel'
import { NO_BAR_SLOTS, WindowBarSlots } from '../WindowBar'
import { WorkTimeline } from './WorkTimeline'
import '../bots/bots.css'
import './details-panel.css'
import { prefs, usePref } from '../../lib/prefs'
import { useTr } from '../../lib/use-language'

/** A tab of the panel: a view, the side chat, the plan, one of the bot's threads, or a conversation with another bot. */
export type DetailsTab = PanelView | 'chat' | 'plan' | ThreadTab | ConversationTab

/** The bot's own chat, a view only beside one of its threads. */
const SIDE_CHAT = { id: 'chat', label: 'Side chat', icon: 'bubble.left.and.bubble.right', key: 'h' }

/** Every view, and the threads' and plans' tabs (the panel itself knows which are this bot's). */
const anyTab = (tab: string) => isThreadTab(tab) || isPlanTab(tab) || isConversationTab(tab) || tab === SIDE_CHAT.id || tab === PLAN_VIEW.id || PANEL_VIEWS.some((v) => v.id === tab)

/** Shows `view` of the panel, in the pane that has its tab or as a new tab of the first. */
export const showPanelView = (view: DetailsTab) => prefs.panelLayout.set(showView(panelLayout(prefs.panelLayout.get(), anyTab), view))

/** The bot's work that has a tab of its own in the panel: a task with a thread, but `except` (the thread the panel
 * sits beside). */
export const panelThreads = (bot: Bot | null | undefined, except?: string) => (bot?.work ?? []).filter((t) => t.thread && t.id !== except)

/** Opens one of the chat's bot's threads as a tab of the panel beside the chat (a chat's `Planning · …` notice):
 * false when the thread isn't among the bot's work, so the panel has no tab for it. */
export const OpenPanelThread = createContext<((taskId: string) => boolean) | null>(null)

/** Opens a conversation between bots: by default as a tab of the open panel. */
export const OpenConversation = createContext<(id: string) => void>((id) => showPanelView(conversationTab(id)))

/** Opens the plan of the plan thread shown as a tab of the panel, as a tab of its own: the latest (`version` null) or
 * one version. Without it (the thread is the window's own) the thread opens its plan in its own panel. */
export const OpenPanelPlan = createContext<((taskId: string, version: number | null) => void) | null>(null)

/** Splits the panel into two panes, or joins them. */
export function splitPanel() {
  const next = toggleSplit(panelLayout(prefs.panelLayout.get(), anyTab))
  analytics.track({ event: 'panel_split', on: next.length > 1 })
  prefs.panelLayout.set(next)
}

/**
 * The panel beside a conversation: one pane, or two with the second under the first (Split panel). A pane has the
 * bot's views as tabs (what it does in Details, its computer, library and memory, how it is set up in Settings, a web
 * page in Browser), each closing on its own, and `+` for its chooser, which is all a new panel shows. A view has one
 * tab, so opening it in a pane takes it from the other. The layout is the same for every bot on this device. Docked,
 * the window's bar holds the panel's buttons; as a sheet (`docked` false) they end its first row. A row of a task a
 * thread has opens that thread as a tab of its pane, named by the task, beside the views; it closes like them and goes
 * when its task leaves the box. A group has no panes: its avatar, then its bots. Beside one of the bot's threads
 * (`thread`) the panel leaves that thread's own tab out, its Terminal opens in the thread's folder, and `sideChat`
 * (the bot's chat) is one more view; beside a plan thread, so is its plan (`plan`).
 */
export function DetailsPanel({ botId, routineId, editGroup, openArtifact, openCard, share, close, docked, thread, sideChat, plan }: {
  botId: string
  routineId: string | null
  editGroup: () => void
  openArtifact: (artifactId: string) => void
  /** Shows the chat at the approval card of a task that needs the user. */
  openCard: (taskId: string) => void
  share: () => void
  close: () => void
  /** Beside the conversation, under the window's bar; false for the sheet of a narrow window. */
  docked: boolean
  /** The thread the panel is beside, when it is beside one. */
  thread?: WorkTask
  /** The bot's chat, as a view beside `thread`. */
  sideChat?: ReactNode
  /** The plan, as a view beside a plan thread (`PlanPanel`). */
  plan?: ReactNode
}) {
  const tr = useTr()
  const store = useStore()
  const bot = store.bots.get(botId) ?? null
  const group = !!bot && isGroup(bot)
  useScreenViewed('bot_details')
  // The Library and the Terminal call the host, so they wait for its answer (and a host this app works with).
  const own = PANEL_VIEWS.filter((v) => (v.id !== 'library' && v.id !== 'terminal') || store.hostSupported)
  // The bot's threads open as tabs too, named by their task; a thread's tab goes with its task.
  const threads = panelThreads(bot, thread?.id)
  // A plan thread's plan opens as a tab too, named by its task with the plan's symbol.
  const plans = threads.filter((t) => t.planDoc)
  // Its threads' conversations too, which a thread's own page opens in this panel: the one shown as well, which the
  // bot's work no longer carries once it ended over a day ago.
  const sides = new Set([bot?.id, thread?.thread, ...panelThreads(bot).map((t) => t.thread)])
  const conversations = bot && !group ? store.conversations.filter((c) => c.members.some((id) => sides.has(id))) : []
  const fixed: PaneView[] = [
    ...own, ...(sideChat ? [SIDE_CHAT] : []), ...(plan ? [PLAN_VIEW] : []),
    ...threads.map((t) => ({ id: threadTab(t.id), label: t.title, icon: 'arrow.triangle.branch', verbatim: true })),
    ...plans.map((t) => ({ id: planTab(t.id), label: t.title, icon: PLAN_VIEW.icon, verbatim: true })),
    ...conversations.map((c) => ({ id: conversationTab(c.id), label: c.name, icon: 'bubble.left.and.bubble.right', verbatim: true })),
  ]
  const [stored, setStored] = usePref(prefs.panelLayout)
  const layout = panelLayout(stored, (tab) => fixed.some((v) => v.id === tab))
  // The version each plan's tab shows: none for the latest.
  const [planVersions, setPlanVersions] = useState<Record<string, number | null>>({})
  const pickPlanVersion = (taskId: string, version: number | null) => setPlanVersions((v) => ({ ...v, [taskId]: version }))
  const openPlan = (taskId: string, version: number | null) => {
    const has = plans.some((t) => t.id === taskId)
    analytics.track({ event: 'plan_tab_opened', outcome: has ? 'shown' : 'no_tab' })
    if (!has) return
    pickPlanVersion(taskId, version)
    setStored(showView(layout, planTab(taskId)))
  }
  // Browsers and terminals open as many tabs as are picked.
  const views = [...fixed, ...multiTabViews(layout.flatMap((p) => p.tabs), own, tr)]
  const view = (id: string, at: number) =>
    !bot ? null : id === 'details' ? (
      <WorkTimeline bot={bot} openCard={openCard} openThread={(taskId) => setStored(showView(layout, threadTab(taskId), at))} openSettings={() => setStored(showView(layout, 'settings', at))}>
        <RoutinesView botId={botId} initialId={routineId} />
        <DevServersSection bot={bot} />
      </WorkTimeline>
    ) : id === 'computer' ? (
      <ComputerTab bot={bot} />
    ) : id === 'library' ? (
      <LibraryView botId={botId} openArtifact={openArtifact} />
    ) : id === 'memory' ? (
      <MemoryCard botId={botId} />
    ) : (
      <BotSettingsPanel botId={botId} />
    )
  const tabTask = (tab: string | null) => (tab && isThreadTab(tab) ? threads.find((t) => threadTab(t.id) === tab) : undefined)
  const tabPlan = (tab: string | null) => (tab && isPlanTab(tab) ? plans.find((t) => planTab(t.id) === tab) : undefined)
  return (
    <div className="details-panel tw:relative tw:h-full tw:bg-background tw:[container:details_/_size]">
      <div className="details-page tw:absolute tw:inset-0">
        {bot && group ? (
          <>
            {docked ? null : <div className="details-actions tw:absolute tw:top-2.5 tw:right-2.5 tw:z-2"><IconButton title="Close details" icon="xmark" size={26} onClick={close} /></div>}
            <div className="details-scroll tw:h-full tw:overflow-y-auto tw:flex tw:flex-col tw:pb-6 scroll-edges" tabIndex={-1} data-autofocus>
              <Identity bot={bot} />
              <GroupMembersList group={bot} editGroup={editGroup} />
            </div>
          </>
        ) : bot ? (
          <>
            <div className="details-panes tw:absolute tw:inset-0 tw:flex tw:flex-col">
              {layout.map((pane, at) => {
                const task = tabTask(pane.shown)
                const planOf = tabPlan(pane.shown)
                const multi = pane.shown ? multiView(pane.shown) : null
                const talk = conversations.find((c) => conversationTab(c.id) === pane.shown)
                return (
                <PanelPane
                  key={at}
                  pane={pane}
                  views={views}
                  first={at === 0}
                  actions={at > 0 || docked ? undefined : <>
                    <IconButton title="Create template" icon="square.and.arrow.up" size={26} onClick={share} />
                    <IconButton title="Split panel" icon="rectangle.split.1x2" size={26} onClick={splitPanel} />
                    <IconButton title="Close details" icon="xmark" size={26} onClick={close} />
                  </>}
                  flush={!!multi || pane.shown === SIDE_CHAT.id || !!task || !!talk}
                  show={(id) => setStored(showView(layout, id, at))}
                  close={(id) => {
                    closeTerminal(store.client, id)
                    setStored(closeView(layout, at, id))
                  }}
                  choose={() => setStored(showChooser(layout, at))}
                >
                  {multi ? <MultiTab bot={bot} thread={thread?.thread} tab={pane.shown!} />
                    : pane.shown === SIDE_CHAT.id ? sideChat
                    : talk ? <SideChat key={talk.id} botId={talk.id} home={thread ? undefined : () => setStored(closeView(layout, at, conversationTab(talk.id)))} />
                    : pane.shown === PLAN_VIEW.id ? <div key={PLAN_VIEW.id} className="fade-in">{plan}</div>
                    : planOf ? <div key={planTab(planOf.id)} className="fade-in"><PlanPanel botId={bot.id} task={planOf} version={planVersions[planOf.id] ?? null} pick={(v) => pickPlanVersion(planOf.id, v)} /></div>
                    : task ? /* No window's bar here: the thread's status shows in the tab. */ <WindowBarSlots.Provider key={task.id} value={NO_BAR_SLOTS}><OpenPanelPlan.Provider value={openPlan}><ThreadChat bot={bot} task={task} openChat={() => openCard(task.id)} /></OpenPanelPlan.Provider></WindowBarSlots.Provider>
                    : pane.shown ? <div key={pane.shown} className="details-tab tw:flex tw:flex-col tw:gap-7 tw:[padding:12px_16px_0] tw:[&_.card-section-rows]:[background:none] tw:[&_.card-section-rows]:[border:1px_solid_var(--border)] tw:[&_.card-section-rows]:[border-radius:var(--radius-l)] tw:[&_.field-box]:bg-surface tw:[&_.detail-note]:wrap-anywhere tw:[&_.memory-content_>_.memory-muted]:wrap-anywhere tw:[&_.detail-note]:[line-height:1.5] tw:[&_.memory-content_>_.memory-muted]:[line-height:1.5] tw:[&_.routine-row_>_span]:min-w-0 tw:[&_.routine-row_>_span]:[white-space:normal] tw:[&_.routine-row_>_span]:wrap-anywhere tw:min-w-0 tw:[&_.value-row_>_*]:min-w-0 tw:[&_.value-row]:gap-3 tw:[&_.value-row_>_:first-child]:min-w-0 tw:[&_.value-row-value]:wrap-anywhere tw:[&_.bot-form]:h-auto tw:[&_.bot-form]:overflow-visible tw:[&_.bot-form]:[background:none] tw:[&_.bot-form-content]:p-0 fade-in">{view(pane.shown, at)}</div> : null}
                </PanelPane>
                )
              })}
            </div>
          </>
        ) : null}
      </div>
    </div>
  )
}

/** The bot's avatar and name, and what runs it (a group: how many bots it has). */
function Identity({ bot }: { bot: Bot }) {
  const store = useStore()
  const group = isGroup(bot)
  return (
    <div className="details-identity tw:flex tw:flex-col tw:items-center tw:[padding:28px_20px_16px] tw:text-center">
      {group ? <GroupAvatar members={store.members(bot)} size={48} /> : <div className="avatar-frame tw:relative tw:flex-none"><BotAvatar bot={bot} size={48} />{bot.lead ? <LeadAgentBadge size={24} interactive /> : null}</div>}
      <span className="details-name tw:mt-2.5 tw:[font-size:calc(16px_*_var(--scale))] tw:font-semibold tw:text-text tw:[text-wrap:balance] tw:wrap-anywhere">{bot.name}</span>
      <span className="details-subtitle tw:mt-1 tw:flex tw:items-center tw:[gap:5px] tw:[font-size:var(--text-callout)] tw:text-secondary tw:flex-wrap tw:justify-center tw:wrap-anywhere">
        {group ? (
          `${bot.members.length} ${bot.members.length === 1 ? 'bot' : 'bots'}`
        ) : (
          <>
            <AgentIcon registry={store.agentRegistry(bot.backend)} size={12} />
            {store.backendName(bot.backend)}
            {bot.model ? ` · ${bot.model}` : null}
          </>
        )}
      </span>
    </div>
  )
}

/** A group's bots (Grok Bot's member list); clicking one opens its own chat. */
function GroupMembersList({ group, editGroup }: { group: Bot; editGroup: () => void }) {
  const tr = useTr()
  const store = useStore()
  return (
    <div className="details-members tw:py-0 tw:px-5">
      {store.members(group).map((bot) => (
        <div key={bot.id} className="member-row tw:flex tw:items-center tw:gap-3.5 tw:[width:calc(100%_+_16px)] tw:min-h-12 tw:[margin:0_-8px] tw:py-1 tw:px-2 tw:[border-radius:var(--radius-m)] tw:text-left tw:[transition:background-color_var(--hover),_transform_var(--press)] tw:[&.removable:hover]:[background:var(--bubble-agent)] tw:[&.removable_>_:last-child:not(.member-open)]:opacity-0 tw:[&.removable_>_:last-child:not(.member-open)]:[transition:opacity_var(--hover)] tw:[&.removable:hover_>_:last-child]:opacity-100 tw:[&.removable:focus-within_>_:last-child]:opacity-100 removable">
          <Action className="member-open tw:flex tw:items-center tw:gap-3.5 tw:flex-1 tw:min-w-0 tw:min-h-10 tw:text-left press" title={tr("Open {name}'s own chat").replaceAll('{name}', () => bot.name)} onClick={() => store.setSelection(bot.id)}>
            <BotAvatar bot={bot} size={32} />
            <VStack as="span" gap={1} grow>
              <span className="member-name tw:flex-1 tw:min-w-0 tw:text-text tw:whitespace-nowrap tw:overflow-hidden tw:text-ellipsis">{bot.name}</span>
              {isWorking(bot) ? <Text size="compactSecondary" tone="secondary" className="member-name tw:flex-1 tw:min-w-0 tw:text-text tw:whitespace-nowrap tw:overflow-hidden tw:text-ellipsis">{tr(bot.activity || 'Working…')}</Text> : null}
            </VStack>
          </Action>
          {group.members.length > 1 && !group.conversation ? <IconButton title={tr('Remove {name} from the group').replaceAll('{name}', () => bot.name)} icon="xmark" onClick={() => store.removeMember(group, bot.id)} /> : null}
        </div>
      ))}
      {group.conversation ? null : (
        <Action className="member-row tw:flex tw:items-center tw:gap-3.5 tw:[width:calc(100%_+_16px)] tw:min-h-12 tw:[margin:0_-8px] tw:py-1 tw:px-2 tw:[border-radius:var(--radius-m)] tw:text-left tw:[transition:background-color_var(--hover),_transform_var(--press)] tw:[&.removable:hover]:[background:var(--bubble-agent)] tw:[&.removable_>_:last-child:not(.member-open)]:opacity-0 tw:[&.removable_>_:last-child:not(.member-open)]:[transition:opacity_var(--hover)] tw:[&.removable:hover_>_:last-child]:opacity-100 tw:[&.removable:focus-within_>_:last-child]:opacity-100 press" onClick={editGroup}>
          <span className="member-add-icon tw:grid tw:[place-items:center] tw:w-8">
            <Icon name="plus" size={16} color="var(--secondary)" />
          </span>
          <Text tone="secondary" className="member-name tw:flex-1 tw:min-w-0 tw:text-text tw:whitespace-nowrap tw:overflow-hidden tw:text-ellipsis">{tr(`Add Member`)}</Text>
        </Action>
      )}
    </div>
  )
}
