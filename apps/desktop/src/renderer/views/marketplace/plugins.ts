import { Observable, useModel } from '../../lib/observable'
import type { BotStore } from '../../store/bot-store'
import { installedSkillId, market, signInFinished, sleep, type InstalledConnector, type InstalledSkill, type MarketConnector, type MarketSkill } from './market-models'
import { signInCode } from './sign-in-code'
import { InstalledConnectorPage } from './installed-connector-page'

/** What's installed on one computer, for the Marketplace and bot settings (kit BotStore's plugin state). */
export class Plugins extends Observable {
  installedConnectors: InstalledConnector[] = []
  installedSkills: InstalledSkill[] = []

  constructor(readonly store: BotStore) {
    super()
  }

  private loaded: Promise<void> | null = null
  /** Each connector's latest sign-in: an earlier one that still waits for the browser gives way to it. */
  private readonly signIns = new Map<string, symbol>()

  /** Reads what's installed once, for a view that only shows it (a `/` command's chip); tried again after a failed read. */
  load() {
    if (!this.store.client) return Promise.resolve()
    return (this.loaded ??= this.refresh().then((read) => { if (!read) this.loaded = null }))
  }

  /** Reads what's installed again; whether the skills were read. */
  async refresh() {
    const client = this.store.client
    if (!client) return false
    const [c, s] = await Promise.allSettled([market.connectors(client), market.skills(client)])
    if (c.status === 'fulfilled') this.installedConnectors = c.value
    if (s.status === 'fulfilled') this.installedSkills = s.value
    this.changed()
    return s.status === 'fulfilled'
  }

  /**
   * Whether the catalog connector `registryName` is installed: rows read Added from what's installed now, not the
   * `installed` flag on a catalog page loaded earlier, so a removal shows at once.
   */
  hasConnector(registryName: string) {
    return this.installedConnectors.some((c) => c.registryName === registryName)
  }

  /** Whether the catalog skill is installed (rows read Added from what's installed now, like connectors). */
  hasSkill(skill: Pick<MarketSkill, 'source' | 'installedId'>) {
    const id = installedSkillId(skill)
    return this.installedSkills.some((s) => s.id === id)
  }

  private async after<T>(op: Promise<T>) {
    const result = await op
    await this.refresh()
    return result
  }

  async installConnector(item: MarketConnector, option: string, inputs: Record<string, string>) {
    return this.after(market.installConnector(await this.store.ready(), item.name, option, inputs))
  }

  async addConnector(body: Parameters<typeof market.addConnector>[1]) {
    return this.after(market.addConnector(await this.store.ready(), body))
  }

  async importConnectors(config: string) {
    return this.after(market.importConnectors(await this.store.ready(), config))
  }

  async finishConnectorSignIn(state: string, code: string | null, error: string | null) {
    return this.after(market.finishConnectorSignIn(await this.store.ready(), state, code, error))
  }

  /**
   * Waits while the user signs in in the computer's browser (the host catches the return), as long as this sign-in is
   * the `latest`: whether it still is.
   * A connector with a saved token reads `none` until then, so only `signedIn` ends the wait, and one still signed in
   * but refused waits for the new sign-in to clear that.
   */
  private async waitForSignIn(id: string, latest: () => boolean) {
    for (let i = 0; i < 150 && latest(); i++) {
      await sleep(2000)
      await this.refresh()
      if (signInFinished(this.installedConnectors.find((c) => c.id === id))) break
    }
    return latest()
  }

  /** The page of installed connector `c`, on this computer's listing and host. */
  connectorPage(c: InstalledConnector) {
    return new InstalledConnectorPage({
      installed: (id) => this.installedConnectors.find((x) => x.id === id),
      refresh: () => this.refresh(),
      details: async (id) => market.connectorDetails(await this.store.ready(), id),
      signIn: (id) => this.signIn(id),
    }, c)
  }

  async removeConnector(id: string) {
    await this.after(market.removeConnector(await this.store.ready(), id))
  }

  async installSkill(source: string) {
    await this.after(market.installSkill(await this.store.ready(), source))
  }

  async addSkill(name: string, description: string, instructions: string) {
    await this.after(market.addSkill(await this.store.ready(), name, description, instructions))
  }

  async removeSkill(id: string) {
    await this.after(market.removeSkill(await this.store.ready(), id))
  }

  /**
   * Signs in to a remote connector (host/src/market/oauth.rs). With an `app` callback the system
   * browser returns `codync://oauth?…` and the code goes to the host; with `host` the browser
   * returns to the host directly and we wait for the connector to flip to signed in.
   * A sign-in with a code (GitHub) shows the code first, then waits the same way.
   * False when the user cancels, or starts over while this one still waits, so the caller stops there too.
   */
  async signIn(id: string) {
    const attempt = Symbol(id)
    this.signIns.set(id, attempt)
    const plan = await market.connectorSignIn(await this.store.ready(), id)
    if (!URL.canParse(plan.url)) return false
    if (plan.code) {
      if (!(await signInCode.ask(plan.code))) return false
      window.codync.app.copy(plan.code)
    }
    if (plan.callback !== 'app') {
      void window.codync.app.openExternal(plan.url)
      return this.waitForSignIn(id, () => this.signIns.get(id) === attempt)
    }
    let back: string
    try {
      back = await window.codync.app.authenticate(plan.url, window.codync.appScheme)
    } catch {
      return false
    }
    const items = new URL(back).searchParams
    await this.finishConnectorSignIn(items.get('state') ?? '', items.get('code'), items.get('error_description') ?? items.get('error'))
    return true
  }
}

const byStore = new WeakMap<BotStore, Plugins>()

export function pluginsFor(store: BotStore) {
  let p = byStore.get(store)
  if (!p) byStore.set(store, (p = new Plugins(store)))
  return p
}

/** The store's plugin state, re-rendering on its changes. */
export const usePlugins = (store: BotStore) => useModel(pluginsFor(store))
