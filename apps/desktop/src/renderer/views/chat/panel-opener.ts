import { createContext } from 'react'
import { conversationTab, threadTab } from '@shared/panel-layout'
import type { BotStore } from '../../store/bot-store'

/** Opens things in the panel beside the conversation they are clicked in. */
export interface PanelOpener {
  /** One of this computer's threads, whichever bot's; false (the user told) once it is gone. */
  thread: (botId: string, taskId: string) => Promise<boolean>
  /** A conversation between bots. */
  conversation: (id: string) => void
  /** Bot `botId`'s Settings, when the panel is that bot's. */
  settings: (botId: string) => (() => void) | undefined
  /** The plan of the plan thread shown as a tab of the panel: the latest (`version` null) or one version. Without it
   * (nothing here is a tab) the thread opens its plan in its own panel. */
  plan?: (taskId: string, version: number | null) => void
}

/**
 * The one way a chat, a thread or a panel opens a thread or a conversation: as a tab of the panel beside the user, given by
 * whatever owns that panel, never another page of the window (docs/design/ui-conventions.md, "Threads open beside the
 * user"). Null: nothing here has a panel, so nothing opens.
 */
export const OpenBeside = createContext<PanelOpener | null>(null)

/** What opens in a panel through `show`, from its tab `from` (none: from the conversation beside it). `owner`: the bot
 * whose views the panel has. */
export const panelOpener = (store: BotStore, show: (tab: string, from?: string) => void, owner: string | null, from?: string): PanelOpener => ({
  thread: async (botId, taskId) => {
    const found = await store.findThread(botId, taskId)
    if (found) show(threadTab(taskId), from)
    return found
  },
  conversation: (id) => show(conversationTab(id), from),
  settings: (botId) => (botId === owner ? () => show('settings', from) : undefined),
})
