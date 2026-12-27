import { conversationTab, isConversationTab, isPlanTab, isThreadTab, PANEL_VIEWS, threadTab, type PanelLayout } from '@shared/panel-layout'
import { isGroup, type Bot } from '@shared/models'
import { isPlan } from '@shared/plans'
import { agentOf, type WorkTask } from '@shared/work'
import type { BotStore } from '../../store/bot-store'
import { tabName } from './conversation-state'
import type { PaneView } from './PanelPane'
import { PLAN_VIEW } from './PlanPanel'

/** The bot's own chat, a view only beside one of its threads. */
export const SIDE_CHAT: PaneView = { id: 'chat', label: 'Side chat', icon: 'bubble.left.and.bubble.right', key: 'h' }

/** What the panel beside a conversation has: its views, and whether they are the ones every bot's panel shares. */
export interface PanelKind {
  views: readonly PaneView[]
  shared: boolean
  /** The tabs a panel with its own starts from. */
  start: PanelLayout
  /** The tab of what the panel sits beside, which it never opens itself. */
  home: string
  /** Whose page the panel is beside: the thread, then its bot. */
  beside: readonly string[]
}

/** The panel beside `bot`'s chat, or beside its thread `thread`: every view of the bot (its chat and a plan thread's plan
 * too beside a thread), a group's Details (its bots), and a Browser and a Terminal for a thread without a bot. */
export function panelKind(store: BotStore, bot: Bot | null, thread?: WorkTask): PanelKind {
  const at = { home: thread ? threadTab(thread.id) : conversationTab(bot?.id ?? ''), beside: [thread?.thread, bot?.id].filter((id) => !!id) as string[] }
  // The Library and the Terminal call the host, so they wait for its answer (and a host this app works with).
  const all = PANEL_VIEWS.filter((v) => (v.id !== 'library' && v.id !== 'terminal') || store.hostSupported)
  if (bot && isGroup(bot)) return { views: all.filter((v) => v.id === 'details'), shared: false, start: [{ tabs: ['details'], shown: 'details' }], ...at }
  const plan = thread && isPlan(thread) ? [PLAN_VIEW] : []
  if (bot?.plain) return { views: [...plan, ...all.filter((v) => v.id === 'browser' || v.id === 'terminal')], shared: false, start: [], ...at }
  return { views: [...all, ...(thread ? [SIDE_CHAT] : []), ...plan], shared: true, start: [], ...at }
}

/** What the tab `tab` shows when it is a thread, a plan or a conversation, named by it (`beside`: as `PanelKind` has
 * it); null for one that is gone. */
export type OwnTab =
  | { kind: 'thread' | 'plan'; bot: Bot; task: WorkTask; view: PaneView }
  | { kind: 'conversation'; talk: Bot; view: PaneView }

export function ownTab(store: BotStore, tab: string, beside: readonly string[] = []): OwnTab | null {
  const id = tab.slice(tab.indexOf(':') + 1)
  const view = (label: string, icon: string): PaneView => ({ id: tab, label, icon, verbatim: true })
  if (isConversationTab(tab)) {
    const talk = store.bots.get(id)
    return talk?.conversation ? { kind: 'conversation', talk, view: view(tabName(talk, store.bots, beside), 'bubble.left.and.bubble.right') } : null
  }
  const of = isThreadTab(tab) || isPlanTab(tab) ? store.threadOf(id) : undefined
  if (!of) return null
  if (isThreadTab(tab)) return { kind: 'thread', ...of, view: { ...view(of.task.title, 'arrow.triangle.branch'), bot: of.bot, agent: agentOf(of.task, of.bot) ?? undefined } }
  return of.task.planDoc ? { kind: 'plan', ...of, view: view(of.task.title, PLAN_VIEW.icon) } : null
}

/** The tabs a panel of `kind` can show (`panelLayout`'s `keeps`, which asks for a multi view's tab by its view). */
export const keepsTab = (store: BotStore, { views, home }: PanelKind) => (tab: string) =>
  views.some((v) => v.id === tab) || (tab !== home && ownTab(store, tab) !== null)
