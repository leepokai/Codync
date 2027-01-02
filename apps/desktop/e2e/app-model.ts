import { expect, type Page } from '@playwright/test'
import type { AgentSetup } from '../src/shared/agent-setups.ts'
import type { UpdateState } from '../src/shared/ipc.ts'
import type { Backend, Hello } from '../src/shared/models.ts'
import type { Network, NetworkComputer, NetworkView } from '../src/shared/network.ts'
import { api, d1, hostAuth, sandbox } from './sandbox.ts'

// The app model, reached through React's fiber tree: what a spec reads or changes beyond what the bridge offers.

type Store = { computer: { id: string }; hostName: string; rev: number; bots: Map<string, { id: string; name: string; lead?: boolean; createdAt: number }> }
type App = {
  computers: { id: string }[]; stores: Map<string, Store>; local: Store | null; changed(): void
  cloud: { keepInOtherAccount(store: Store): void; reconsiderMove(): void; changed(): void }
}
export const other = 'e2e-other-computer'

/** Gives the page `window.e2eApp()`: the app model, from the React context provider that holds it. */
async function exposeApp(page: Page) {
  await page.evaluate(() => {
    const w = window as unknown as { e2eApp?: () => unknown }
    w.e2eApp ??= () => {
      const root = document.querySelector('#root') as unknown as Record<string, { child: unknown }>
      type Fiber = { memoizedProps?: { value?: { stores?: unknown; computers?: unknown } }; child?: Fiber; sibling?: Fiber }
      const queue = [Object.entries(root).find(([k]) => k.startsWith('__reactContainer'))?.[1] as Fiber | undefined]
      while (queue.length) {
        const fiber = queue.shift()
        const value = fiber?.memoizedProps?.value
        if (value && value.stores instanceof Map && Array.isArray(value.computers)) return value
        for (let f = fiber?.child; f; f = f.sibling) queue.push(f)
      }
      return undefined
    }
  })
}

/** [`exposeApp`], once the app has reached this computer's host: a window that just loaded hasn't yet. */
async function exposeConnectedApp(page: Page) {
  await exposeApp(page)
  await page.waitForFunction(() => {
    const local = (window as unknown as { e2eApp(): App | undefined }).e2eApp()?.local as unknown as { hello: Hello | null } | null | undefined
    return Boolean(local?.hello)
  }, undefined, { timeout: 60_000 })
}

/** The bots (and groups) this computer's host has, once the app has caught up with the host's events. */
export async function localBots(page: Page) {
  await exposeApp(page)
  // A sandbox just started may not show its own computer yet: until it does, nothing has been read (-1).
  const read = () => page.evaluate(() => {
    const app = (window as unknown as { e2eApp(): App | undefined }).e2eApp()
    return app?.local ? { rev: app.local.rev, bots: [...app.local.bots.values()].map(({ id, name, lead, createdAt }) => ({ id, name, lead: Boolean(lead), createdAt })) } : { rev: -1, bots: [] }
  })
  // The app's rev is the last bot or entry change it has, and `hello.rev` counts every change (a setting, a login
  // profile): caught up is when the host has no bot or entry change after the app's.
  await expect.poll(async () => (await read()).rev >= 0 && !(await botChangeAfter((await read()).rev)), { timeout: 60_000 }).toBe(true)
  return (await read()).bots
}

/** The bot and entry events the app's rev counts (`bot-sync.ts`), by the rev each carries. */
const changeRev = (event: { type: string; rev?: number; bot?: { rev: number }; entry?: { rev: number } }) =>
  event.type === 'bot' ? event.bot?.rev : event.type === 'botDeleted' ? event.rev : event.type === 'entry' || event.type === 'threadEntry' ? event.entry?.rev : undefined

/** Whether the sandbox host has a bot or entry change after `rev`: its catch-up from `rev` (the events it sends at once,
 * then nothing while nothing changes) holds one. */
async function botChangeAfter(rev: number) {
  const { port } = sandbox()
  const stop = new AbortController()
  // sleep-ok: the catch-up stream never ends, so its silence is the answer; no event marks "nothing more".
  const quiet = setTimeout(() => stop.abort(), 1500)
  let text = ''
  try {
    const res = await fetch(`http://127.0.0.1:${port}/events?since=${rev}`, {
      headers: hostAuth(), signal: stop.signal,
    })
    const decoder = new TextDecoder()
    for await (const chunk of res.body ?? []) text += decoder.decode(chunk as Uint8Array, { stream: true })
  } catch (error) {
    if (!stop.signal.aborted) throw error
  } finally {
    clearTimeout(quiet)
  }
  return text.split('\n').filter((line) => line.startsWith('data: ')).some((line) => (changeRev(JSON.parse(line.slice(6))) ?? 0) > rev)
}

/** Until the window loads again, shows this computer as one whose agents have no default login and that started no thread
 * without a bot yet: a developer's own CLIs are signed in, so no sandbox is such a computer by itself. */
export async function withoutDefaultLogins(page: Page) {
  await exposeConnectedApp(page)
  await page.evaluate(() => {
    type Host = { hello: { backends: { defaultLogin?: boolean }[] } | null; lastPlainThread(): Promise<null>; changed(): void }
    const host = (window as unknown as { e2eApp(): App | undefined }).e2eApp()?.local as unknown as Host | null | undefined
    if (!host?.hello) throw new Error('No app model with a local computer.')
    host.hello = { ...host.hello, backends: host.hello.backends.map((b) => ({ ...b, defaultLogin: false })) }
    host.lastPlainThread = () => Promise.resolve(null)
    host.changed()
  })
}

/** Until the window loads again, shows the agent `id` as the host lists it with `fields`: no test takes this computer's Node.js away. */
export async function showAgentAs(page: Page, id: string, fields: Partial<Backend>) {
  await exposeConnectedApp(page)
  await page.evaluate(([id, fields]) => {
    type Host = { hello: { backends: Backend[] } | null; changed(): void }
    const host = (window as unknown as { e2eApp(): App | undefined }).e2eApp()?.local as unknown as Host | null | undefined
    if (!host?.hello?.backends.some((b) => b.id === id)) throw new Error(`No local computer with the agent ${id}.`)
    host.hello = { ...host.hello, backends: host.hello.backends.map((b) => (b.id === id ? { ...b, ...fields } : b)) }
    host.changed()
  }, [id, fields] as const)
}

/** Until the window loads again, shows this computer's host as an older one, whose `hello` lacks `keys`: a sandbox runs
 * no older host. What the host itself does stays. */
export async function showOlderHost(page: Page, keys: (keyof Hello)[]) {
  await exposeConnectedApp(page)
  await page.evaluate((keys) => {
    type Host = { hello: Hello | null; changed(): void }
    const host = (window as unknown as { e2eApp(): App | undefined }).e2eApp()?.local as unknown as Host | null | undefined
    if (!host?.hello) throw new Error('No app model with a local computer.')
    host.hello = { ...host.hello, ...Object.fromEntries(keys.map((key) => [key, undefined])) }
    host.changed()
  }, keys)
}

/** Until the window loads again, tells it `update` about Codync's own updates, which a sandbox (a development build) has
 * none of. A page can't change what the main process says, so whatever shows it (`useUpdates`) is given this instead. */
export async function showUpdate(page: Page, update: Partial<UpdateState>) {
  await exposeConnectedApp(page)
  // Until the two that are always in the window, the rail's badge and the dialogs (`MainPrompts`), have read what the main
  // process says: that can take a moment longer than the rail, and would replace this.
  await expect(() => page.evaluate((update) => {
    type Hook = { memoizedState: unknown; queue: { dispatch(state: object): void } | null; next: Hook | null }
    type Fiber = { memoizedState: Hook | null; child: Fiber | null; sibling: Fiber | null }
    const root = document.querySelector('#root') as unknown as Record<string, { stateNode: { current: Fiber } }>
    const fibers: (Fiber | null | undefined)[] = [Object.entries(root).find(([key]) => key.startsWith('__reactContainer'))?.[1].stateNode.current]
    const readers: (() => void)[] = []
    while (fibers.length) {
      const fiber = fibers.pop()
      if (!fiber) continue
      for (let hook = fiber.memoizedState; hook; hook = hook.next) {
        const { memoizedState: state, queue } = hook
        if (state && typeof state === 'object' && 'availableVersion' in state) readers.push(() => queue?.dispatch({ ...state, ...update }))
      }
      fibers.push(fiber.child, fiber.sibling)
    }
    if (readers.length < 2) throw new Error("The rail's badge and the window's dialogs have not both read the update state.")
    for (const tell of readers) tell()
  }, update)).toPass({ timeout: 10_000 })
}

/** Until the window loads again, puts this computer in a network with another one of the user's, `laptop` (a sandbox is in
 * none), and holds back which bots from there a group here can take in: `tell` answers all who asked, and who asks later,
 * with `bots` (the host's `groupBots`). */
export async function holdGroupBots(page: Page) {
  await exposeConnectedApp(page)
  await page.evaluate(() => {
    type Client = { call(method: string, ...rest: unknown[]): Promise<unknown> }
    type Host = { client: Client; network: NetworkView | null; setNetwork(view: NetworkView): void }
    const host = (window as unknown as { e2eApp(): App | undefined }).e2eApp()!.local as unknown as Host
    const { client } = host
    const call = client.call.bind(client)
    const told = new Promise((tell) => Object.assign(window, { e2eTellGroupBots: tell }))
    client.call = (method, ...rest) => (method === 'groupBots' ? told : call(method, ...rest))
    const computer = (name: string, fields: Partial<NetworkComputer>): NetworkComputer =>
      ({ name, role: 'member', me: false, online: true, canRemove: false, canPromote: false, agents: [], ...fields })
    const laptop = computer('laptop', { own: true, agents: [{ id: 'far-1', name: 'Far 1', kind: 'codync' }] })
    const home: Network = {
      id: 'e2e', key: 'e2e', name: 'home', computer: 'here', role: 'member', canInvite: false, canRecover: false, connector: 'public',
      computers: [computer('here', { me: true }), laptop], rules: [],
    }
    host.setNetwork({ assistants: false, assistantsAvailable: false, ...host.network, joined: true, networks: [home] })
  })
  return { tell: (bots: object[]) => page.evaluate((bots) => (window as unknown as { e2eTellGroupBots(answer: object): void }).e2eTellGroupBots({ bots }), bots) }
}

/** Until the window loads again, shows what a sandbox has none of at the rail: a release to update to at its foot (`update`),
 * the notice that this computer is in another account (`notice`), and an install that failed (`failedInstall`). */
export async function showOnRail(page: Page, { update = false, notice = false, failedInstall = false }: { update?: boolean; notice?: boolean; failedInstall?: boolean }) {
  await exposeConnectedApp(page)
  await page.evaluate(({ notice, failedInstall }) => {
    const app = (window as unknown as { e2eApp(): App | undefined }).e2eApp()
    const local = app?.local as unknown as { setupNotices: AgentSetup[]; changed(): void } | null | undefined
    if (!app || !local) throw new Error('No app model with a local computer.')
    if (notice) Object.defineProperty(app.cloud, 'mismatch', { configurable: true, value: { email: null } })
    else delete (app.cloud as { mismatch?: unknown }).mismatch
    app.cloud.changed()
    local.setupNotices = failedInstall ? [{ backend: 'devin', step: 'install', term: 'e2e-failed', command: 'install', state: 'failed', code: 1, elapsed: 0 }] : []
    local.changed()
  }, { notice, failedInstall })
  await showUpdate(page, { supported: update, availableVersion: update ? '99.0.0' : null })
}

/** Adds or removes a stand-in second computer: this one under another id and name (one real computer is all a sandbox has). */
export async function standIn(page: Page, on: boolean) {
  await exposeConnectedApp(page)
  await page.evaluate(([on, other]) => {
    const app = (window as unknown as { e2eApp(): App | undefined }).e2eApp()
    if (!app?.local) throw new Error('No app model with a local computer.')
    const local = app.local
    if (on) {
      const computer = { ...(app.computers.find((c) => c.id === local.computer.id) ?? local.computer), id: other, name: 'Other Mac' }
      // Its methods run on the real store, whose private fields a proxy lacks.
      const bound = (t: Store, p: string | symbol) => { const v = Reflect.get(t, p, t) as unknown; return typeof v === 'function' ? (v as (...a: unknown[]) => unknown).bind(t) : v }
      const shown = { ...local.computer, id: other, name: 'Other Mac' }
      // Its workflows: this one's, and one more that waits for an approval (one array per list this one has).
      const waiting = { id: 'e2e-waiting', title: 'Waiting e2e', revision: 1, enabled: true, updatedAt: 0, running: 'approval' }
      let real: unknown[] = []
      let listed: unknown[] = []
      const workflows = (t: Store) => {
        const now = Reflect.get(t, 'workflows', t) as unknown[]
        if (now !== real) { real = now; listed = [...now, waiting] }
        return listed
      }
      const store = new Proxy(local, { get: (t, p) => (p === 'computer' ? shown : p === 'hostName' ? 'Other Mac' : p === 'workflows' ? workflows(t) : bound(t, p)) })
      app.computers = [...app.computers, computer]
      app.stores.set(other, store)
    } else {
      app.computers = app.computers.filter((c) => c.id !== other)
      app.stores.delete(other)
    }
    app.changed()
  }, [on, other] as const)
}

/** Answers the app's "Move this computer to your account?" prompt: Keep it there (`on`), or forgets that answer. */
async function keepOut(page: Page, on: boolean) {
  await exposeConnectedApp(page)
  await page.evaluate((on) => {
    const app = (window as unknown as { e2eApp(): App | undefined }).e2eApp()
    if (!app?.local) throw new Error('No app model with a local computer.')
    if (on) app.cloud.keepInOtherAccount(app.local)
    else app.cloud.reconsiderMove()
  }, on)
}

/**
 * Puts the sandbox's computer in `user`'s account on its local cloud (the spec reconnects the host when it's ready to),
 * and returns what puts it back in the account it was in. A signed-in sandbox app asks to move the computer back
 * meanwhile: that prompt is answered Keep it there, or it covers the window, and left in the other account it covers
 * every later spec too.
 */
export async function moveComputerTo(page: Page, user: string): Promise<{ restore: () => Promise<void> }> {
  const [computer] = d1('SELECT id, owner_user_id AS owner, claimed_at AS claimed FROM computers LIMIT 1') as { id: string; owner: string | null; claimed: number | null }[]
  const { id, owner, claimed } = computer!
  await keepOut(page, true)
  d1(`INSERT OR IGNORE INTO accounts(user_id, email, created_at) VALUES ('${user}', NULL, ${Date.now()});
    UPDATE computers SET owner_user_id = '${user}', claimed_at = ${Date.now()} WHERE id = '${id}'`)
  const restore = async () => {
    d1(`UPDATE computers SET owner_user_id = ${owner === null ? 'NULL' : `'${owner}'`}, claimed_at = ${claimed ?? 'NULL'} WHERE id = '${id}'`)
    await api(page, 'setCloud', { enabled: false })
    await api(page, 'setCloud', { enabled: true })
    await expect.poll(async () => (await api<{ owner?: { userId: string } | null }>(page, 'cloudStatus', {})).owner?.userId ?? null, { timeout: 30_000 }).toBe(owner)
    await keepOut(page, false)
  }
  return { restore }
}
