import type { PanelPane } from '@shared/panel-layout'
import { Observable } from '../lib/observable.ts'

/** How one conversation's side panel was left. */
export interface SidePanelState {
  open: boolean
  /** Maximized over the conversation. */
  filled: boolean
  /** The tabs of a thread without a bot (a bot's panel keeps its own in `prefs.panelLayout`). */
  pane: PanelPane
  /** A plan thread's panel opened by itself on its plan, which it does once. */
  planShown: boolean
}

const NEW: SidePanelState = { open: false, filled: false, pane: { tabs: [], shown: null }, planShown: false }

/** Each conversation's side panel as the user left it, by bot id (a chat) or `<bot>/thread/<task>`, while the app runs. */
export class SidePanels extends Observable {
  #panels = new Map<string, SidePanelState>()

  get(id: string) {
    return this.#panels.get(id) ?? NEW
  }

  set(id: string, change: Partial<SidePanelState>) {
    this.#panels.set(id, { ...this.get(id), ...change })
    this.changed()
  }

  /** A deleted bot's: its chat's and its threads'. */
  removeBot(bot: string) {
    for (const id of [...this.#panels.keys()]) if (id === bot || id.startsWith(`${bot}/`)) this.#panels.delete(id)
    this.changed()
  }
}
