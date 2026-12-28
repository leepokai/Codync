import { Observable } from '../../lib/observable.ts'
import { installedStatus, lastError, reconnectAction, type InstalledStatus, type ReconnectAction } from './installed-connector.ts'
import { errorText, needsReconnect, type ConnectorDetails, type InstalledConnector } from './market-models.ts'

/** What the page asks of the computer: the listing, the page's check, and a sign-in (`Plugins` in the app). */
export interface ConnectorPageHost {
  installed(id: string): InstalledConnector | undefined
  refresh(): Promise<unknown>
  details(id: string): Promise<ConnectorDetails>
  /** False when the user cancelled it. */
  signIn(id: string): Promise<boolean>
}

/**
 * An installed connector's page (InstalledConnectorSheet.tsx renders it; kit InstalledConnectorPageModel.swift,
 * Android InstalledConnectorPageModel.kt): its `connectorDetails`, whether a check or a Reconnect runs, and why one
 * failed. The view only shows this and sends its intents.
 */
export class InstalledConnectorPage extends Observable {
  details: ConnectorDetails | null = null
  loading = false
  busy = false
  /** Why `connectorDetails` failed: the Connection card's problem. */
  requestError: string | null = null
  /** Why a Reconnect failed. */
  actionError: string | null = null
  /** Reconnect asks for new key values: the view shows the key editor. */
  replacingKey = false
  /** A Reconnect has started here, so one waiting on the first check must not run again. */
  reconnected = false
  #load = 0

  private readonly host: ConnectorPageHost
  readonly connector: InstalledConnector

  constructor(host: ConnectorPageHost, connector: InstalledConnector) {
    super()
    this.host = host
    this.connector = connector
  }

  /** The listing as it is now, so a Reconnect done here shows at once. */
  get current() {
    return this.host.installed(this.connector.id) ?? this.connector
  }

  get status(): InstalledStatus {
    return installedStatus(this.current, this.details, this.loading, this.requestError)
  }

  get lastError() {
    return lastError(this.details)
  }

  get action(): ReconnectAction {
    return reconnectAction(this.current, this.details)
  }

  /** Checks the connector again; an older check that answers late is dropped. */
  async load() {
    const load = ++this.#load
    this.loading = true
    this.changed()
    try {
      const details = await this.host.details(this.connector.id)
      if (load !== this.#load) return
      this.details = details
      this.requestError = null
      // Its check may have just recorded a refused key: the library's row follows.
      if (details.needsReconnect !== needsReconnect(this.current)) void this.host.refresh()
    } catch (e) {
      if (load === this.#load) this.requestError = errorText(e)
    } finally {
      if (load === this.#load) {
        this.loading = false
        this.changed()
      }
    }
  }

  /**
   * Opens the page: its check, and the row's Reconnect when it opened from one. A sign-in starts at once; a key editor
   * opened as the page mounts closes at once, so it waits for the first check and is skipped when the page's own
   * Reconnect ran meanwhile; a check again is that first check, so it runs once.
   */
  async open(startReconnect: boolean) {
    if (startReconnect && this.action === 'signIn') void this.reconnect()
    await this.load()
    if (startReconnect && this.action === 'replaceKey' && !this.reconnected) await this.reconnect()
  }

  /** Signs in again (and waits for that sign-in to clear the refusal), asks for new keys, or checks again. */
  async reconnect() {
    this.reconnected = true
    if (this.action === 'replaceKey') {
      this.replacingKey = true
      this.changed()
      return
    }
    const signIn = this.action === 'signIn'
    this.busy = true
    this.actionError = null
    this.changed()
    try {
      if (signIn && !(await this.host.signIn(this.connector.id))) return
      await this.host.refresh()
      await this.load()
    } catch (e) {
      this.actionError = errorText(e)
    } finally {
      this.busy = false
      this.changed()
    }
  }

  closeKeyEditor() {
    this.replacingKey = false
    this.changed()
  }

  /** The key editor saved (the host checked the keys): the listing and the page follow. */
  async keySaved() {
    await this.host.refresh()
    await this.load()
  }
}
