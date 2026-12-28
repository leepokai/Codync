import { createContext } from 'react'
import { conversationTab, panelLayout, showView, threadTab } from '@shared/panel-layout'
import { prefs } from '../../lib/prefs'
import type { BotStore } from '../../store/bot-store'
import { browserTabFor } from './BrowserTab'
import { keepsTab, panelKind } from './panel-views'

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
  /** A reply's web link in a new Browser tab of the panel: false, and nothing opened, when `browserTabFor` refuses it
   * (only http and https pages, never the app's own). `writer`: the bot whose reply it is (a group's member). */
  browser: (writer: string, link: string) => boolean
}

/**
 * The one way a chat, a thread or a panel opens a thread or a conversation: as a tab of the panel beside the user, given by
 * whatever owns that panel, never another page of the window (docs/design/ui-conventions.md, "Threads open beside the
 * user"). Null: nothing here has a panel, so nothing opens.
 */
export const OpenBeside = createContext<PanelOpener | null>(null)

/** What opens in a panel through `show`, from its tab `from` (none: from the conversation beside it). `panel.bot`: the
 * bot whose panel it is, whose views it has when they are the `shared` ones. */
export const panelOpener = (store: BotStore, show: (tab: string, from?: string) => void, panel: { bot: string; shared: boolean }, from?: string): PanelOpener => {
  const owner = panel.shared ? panel.bot : null
  return {
    thread: async (botId, taskId) => {
      const found = await store.findThread(botId, taskId)
      if (found) show(threadTab(taskId), from)
      return found
    },
    conversation: (id) => show(conversationTab(id), from),
    settings: (botId) => (botId === owner ? () => show('settings', from) : undefined),
    // The tab's address is kept for the panel's bot, whose Browser tab reads it.
    browser: (_writer, link) => {
      const tab = browserTabFor(panel.bot, link)
      if (tab) show(tab, from)
      return tab !== null
    },
  }
}

/** A group's panel has no Browser: a reply's link opens beside the chat of the member `botId` that wrote it. */
export function browserBesideMember(store: BotStore, botId: string, link: string): boolean {
  const member = store.bots.get(botId)
  const tab = member ? browserTabFor(botId, link) : null
  if (!member || !tab) return false
  prefs.panelLayout.set(showView(panelLayout(prefs.panelLayout.get(), keepsTab(store, panelKind(store, member))), tab))
  store.sidePanels.set(botId, { open: true })
  store.setSelection(botId)
  return true
}
