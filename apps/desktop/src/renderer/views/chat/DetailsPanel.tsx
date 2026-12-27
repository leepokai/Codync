import { Action } from '../../components/Primitives'
import { fill } from '@shared/fill'
import { memberLine } from '@shared/groups-across'
import { multiView, planTab, showChooser, threadTab } from '@shared/panel-layout'
import { isGroup, isWorking, type Bot } from '@shared/models'
import type { WorkTask } from '@shared/work'
import { useCallback, useMemo, useState, type ReactNode } from 'react'
import { AgentIcon } from '../../components/AgentIcon'
import { BotAvatar, GroupAvatar } from '../../components/Avatar'
import { IconButton } from '../../components/Controls'
import { analytics, useScreenViewed } from '../../store/analytics'
import { LeadAgentBadge } from '../../components/LeadAgentBadge'
import { Icon } from '../../components/Icon'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ScrollPage } from '../../components/PageFrame'
import { asBot } from '../../store/bot-mirror'
import { useStore, useStoreRef } from '../../store/context'
import { BotSettingsPanel } from '../bots/BotEditorView'
import { MemoryCard } from '../bots/MemoryView'
import { RoutinesView } from '../routines/RoutinesView'
import { LibraryView } from '../library/LibraryView'
import { DevServersSection } from './DevServersSection'
import { closeTerminal } from './TerminalTab'
import { ComputerTab } from './ComputerTab'
import type { useSidePanel } from './ChatSidePanel'
import { OpenBeside, panelOpener, type PanelOpener } from './panel-opener'
import { ownTab, SIDE_CHAT, type PanelKind } from './panel-views'
import { MultiTab, multiTabViews, PanelPane } from './PanelPane'
import { ThreadChat } from './ThreadChat'
import { SideChat } from './ChatView'
import { PLAN_VIEW, PlanPanel } from './PlanPanel'
import { NO_BAR_SLOTS, WindowBarSlots } from '../WindowBar'
import { WorkTimeline } from './WorkTimeline'
import '../bots/bots.css'
import './details-panel.css'
import { useTr } from '../../lib/use-language'

/**
 * The panel beside a conversation: one pane, or two with the second under the first (Split panel). A pane has the
 * bot's views as tabs (what it does in Details, its computer, library and memory, how it is set up in Settings, a web
 * page in Browser), each closing on its own, and `+` for its chooser, which is all a new panel shows. A view has one
 * tab, so opening it in a pane takes it from the other. The layout is the same for every bot on this device. Docked,
 * the window's bar holds the panel's buttons; as a sheet (`docked` false) they end its first row. A row of a task a
 * thread has opens that thread as a tab beside it, named by the task, and so does everything clicked in a tab that names
 * a thread or a conversation, whichever bot's (`OpenBeside`); closing one goes back to the tab it was opened from. These
 * tabs stay with the conversation the panel sits beside, and go when what they show is gone. A group shows its avatar and
 * its bots, as its Details tab once a thread is opened there. Beside one of the bot's threads (`thread`) the panel leaves
 * that thread's own tab out, its Terminal opens in the thread's folder, and `sideChat` (the bot's chat) is one more
 * view; beside a plan thread, so is its plan (`plan`). A thread without a bot has a Browser and a Terminal.
 */
export function DetailsPanel({ botId, panel, kind, routineId, editGroup, openArtifact, openCard, share, close, docked, thread, sideChat, plan }: {
  botId: string
  /** The panel's tabs (`useSidePanel`). */
  panel: Pick<ReturnType<typeof useSidePanel>, 'layout' | 'tabs'>
  /** What it can show (`panelKind`). */
  kind: PanelKind
  routineId: string | null
  editGroup: () => void
  openArtifact: (artifactId: string) => void
  /** Shows the chat at the approval card of a task that needs the user. */
  openCard: (taskId: string) => void
  /** Makes a template of the bot; absent for a group and a thread without a bot. */
  share?: () => void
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
  const { layout, tabs } = panel
  const deep = layout.flatMap((p) => p.tabs).flatMap((tab) => ownTab(store, tab, kind.beside) ?? [])
  // The version each plan's tab shows: none for the latest.
  const [planVersions, setPlanVersions] = useState<Record<string, number | null>>({})
  const pickPlanVersion = useCallback((taskId: string, version: number | null) => setPlanVersions((v) => ({ ...v, [taskId]: version })), [])
  const openPlan = useCallback((taskId: string, version: number | null) => {
    const has = !!store.threadOf(taskId)?.task.planDoc
    analytics.track({ event: 'plan_tab_opened', outcome: has ? 'shown' : 'no_tab' })
    if (!has) return
    pickPlanVersion(taskId, version)
    tabs.show(planTab(taskId), threadTab(taskId))
  }, [store, tabs, pickPlanVersion])
  // Browsers and terminals open as many tabs as are picked.
  const views = [...kind.views, ...deep.map((t) => t.view), ...multiTabViews(layout.flatMap((p) => p.tabs), kind.views, tr)]
  const view = (id: string, at: number) =>
    !bot ? null : id === 'details' ? (
      <WorkTimeline bot={bot} openCard={openCard} openThread={(taskId) => tabs.show(threadTab(taskId), 'details')} openSettings={() => tabs.show('settings', 'details', at)}>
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
  const members = bot && group ? <><Identity bot={bot} /><GroupMembersList group={bot} editGroup={editGroup} /></> : null
  return (
    <div className="details-panel">
      <div className="details-page">
        {members && !deep.length ? (
          <>
            {docked ? null : <div className="details-actions"><IconButton title="Close details" icon="xmark" size={26} onClick={close} /></div>}
            <ScrollPage className="details-scroll" tabIndex={-1} data-autofocus>{members}</ScrollPage>
          </>
        ) : bot ? (
          <>
            <div className="details-panes">
              {layout.map((pane, at) => {
                const own = pane.shown ? deep.find((t) => t.view.id === pane.shown) : undefined
                const multi = pane.shown ? multiView(pane.shown) : null
                return (
                <PanelPane
                  key={at}
                  pane={pane}
                  reorder={(next) => tabs.set(layout.map((p, i) => i === at ? next : p))}
                  views={views}
                  first={at === 0}
                  actions={at > 0 || docked ? undefined : <>
                    {share ? <><IconButton title="Create template" icon="square.and.arrow.up" size={26} onClick={share} />
                    <IconButton title="Split panel" icon="rectangle.split.1x2" size={26} onClick={tabs.split} /></> : null}
                    <IconButton title="Close details" icon="xmark" size={26} onClick={close} />
                  </>}
                  flush={!!multi || pane.shown === SIDE_CHAT.id || own?.kind === 'thread' || own?.kind === 'conversation'}
                  show={(id) => tabs.show(id, undefined, at)}
                  close={(id) => {
                    closeTerminal(store.client, id)
                    tabs.close(id, at)
                  }}
                  choose={() => tabs.set(showChooser(layout, at))}
                >
                  <PaneOpener show={tabs.show} bot={bot.id} shared={kind.shared} from={pane.shown ?? undefined} plan={openPlan}>
                    {multi ? <MultiTab bot={bot} thread={thread?.thread} tab={pane.shown!} />
                      : pane.shown === SIDE_CHAT.id ? sideChat
                      : pane.shown === PLAN_VIEW.id ? <div key={PLAN_VIEW.id} className="fade-in">{plan}</div>
                      : own?.kind === 'conversation' ? <SideChat key={own.talk.id} botId={own.talk.id} home={!thread && own.talk.members.includes(botId) ? () => tabs.close(own.view.id, at) : undefined} />
                      : own?.kind === 'plan' ? <div key={own.view.id} className="fade-in"><PlanPanel botId={own.bot.id} task={own.task} version={planVersions[own.task.id] ?? null} pick={(v) => pickPlanVersion(own.task.id, v)} /></div>
                      : own ? /* No window's bar here: the thread's status shows in the tab. */ <WindowBarSlots.Provider key={own.task.id} value={NO_BAR_SLOTS}><ThreadChat bot={own.bot} task={own.task} openChat={() => openCard(own.task.id)} /></WindowBarSlots.Provider>
                      : pane.shown ? <div key={pane.shown} className="details-tab fade-in">{members ?? view(pane.shown, at)}</div> : null}
                  </PaneOpener>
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

/** `OpenBeside` for what the panel's tab `from` shows. */
function PaneOpener({ show, bot, shared, from, plan, children }: {
  show: (tab: string, from?: string) => void
  bot: string
  shared: boolean
  from?: string
  plan: PanelOpener['plan']
  children: ReactNode
}) {
  const store = useStoreRef()
  const value = useMemo(() => ({ ...panelOpener(store, show, { bot, shared }, from), plan }), [store, show, bot, shared, from, plan])
  return <OpenBeside.Provider value={value}>{children}</OpenBeside.Provider>
}

/** The bot's avatar and name, and what runs it (a group: how many bots it has). */
function Identity({ bot }: { bot: Bot }) {
  const tr = useTr()
  const store = useStore()
  const group = isGroup(bot)
  const count = bot.members.length + bot.remoteMembers.length
  return (
    <div className="details-identity">
      {group ? <GroupAvatar members={store.members(bot)} size={48} /> : <div className="avatar-frame"><BotAvatar bot={bot} size={48} />{bot.lead ? <LeadAgentBadge size={24} interactive /> : null}</div>}
      <span className="details-name">{bot.name}</span>
      <span className="details-subtitle">
        {group ? (
          <>
            {count === 1 ? tr('1 bot') : fill(tr('{count} bots'), { count: String(count) })}
            {bot.ownedBy ? ` · ${fill(tr('on {computer}'), { computer: bot.ownedBy.computer })}` : null}
          </>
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

/** A group's bots (Grok Bot's member list); clicking one opens its own chat. Those of other computers say where they are.
 * Who is in a group another computer has is changed there. */
function GroupMembersList({ group, editGroup }: { group: Bot; editGroup: () => void }) {
  const tr = useTr()
  const store = useStore()
  const here = group.members.map((id) => store.bots.get(id)).filter((bot): bot is Bot => !!bot)
  const fixed = !!group.conversation || !!group.ownedBy
  const removes = !fixed && here.length + group.remoteMembers.length > 1
  const remove = (bot: Pick<Bot, 'id' | 'name'>) => removes ? <IconButton title={tr('Remove {name} from the group').replaceAll('{name}', () => bot.name)} icon="xmark" onClick={() => store.removeMember(group, bot.id)} /> : null
  return (
    <div className="details-members">
      {here.map((bot) => (
        <div key={bot.id} className="member-row removable">
          <Action className="member-open press" title={tr("Open {name}'s own chat").replaceAll('{name}', () => bot.name)} onClick={() => store.setSelection(bot.id)}>
            <BotAvatar bot={bot} size={32} />
            <VStack as="span" gap={2} grow>
              <Text tone="text" truncate>{bot.name}</Text>
              {isWorking(bot) ? <Text size="compactSecondary" tone="secondary" truncate>{tr(bot.activity || 'Working…')}</Text> : null}
            </VStack>
          </Action>
          {remove(bot)}
        </div>
      ))}
      {group.remoteMembers.map((member) => (
        <div key={member.id} className="member-row removable">
          <span className="member-open">
            <BotAvatar bot={asBot(member)} size={32} animated={false} />
            <VStack as="span" gap={2} grow>
              <Text tone="text" truncate>{member.name}</Text>
              <Text size="compactSecondary" tone="secondary" truncate>{memberLine(member, tr)}</Text>
            </VStack>
          </span>
          {remove(member)}
        </div>
      ))}
      {fixed ? null : (
        <Action className="member-row press" onClick={editGroup}>
          <span className="member-add-icon">
            <Icon name="plus" size={16} color="var(--secondary)" />
          </span>
          <Text tone="secondary" grow>{tr(`Add Member`)}</Text>
        </Action>
      )}
    </div>
  )
}
