import type { Openers, PanelLayout } from '@shared/panel-layout'
import { Observable } from '../lib/observable.ts'

/** How one conversation's side panel, and the artifact over it, were left. */
export interface SidePanelState {
  open: boolean
  /** Maximized over the conversation. */
  filled: boolean
  /** The panel as it was left: for a bot's, its own tabs count (threads, plans, conversations), the views being every
   * bot's in `prefs.panelLayout`; a group and a thread without a bot keep all their tabs here. */
  panes: PanelLayout
  /** Which tab each tab was opened from, where closing it goes back to. */
  openers: Openers
  /** A plan thread's panel opened by itself on its plan, which it does once. */
  planShown: boolean
  /** The artifact open over the conversation (a card or the Library opened it). */
  artifact: string | null
}

const NEW: SidePanelState = { open: false, filled: false, panes: [], openers: {}, planShown: false, artifact: null }

/** Each conversation's side panel and open artifact as the user left them, by bot id (a chat) or `<bot>/thread/<task>`, while the app runs. */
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
