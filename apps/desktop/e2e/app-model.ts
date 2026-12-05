import { expect, type Page } from '@playwright/test'
import { api, d1 } from './sandbox.ts'

// The app model, reached through React's fiber tree: what a spec reads or changes beyond what the bridge offers.

type Store = { computer: { id: string }; hostName: string; rev: number; bots: Map<string, { id: string; name: string; lead?: boolean; createdAt: number }> }
type App = {
  computers: { id: string }[]; stores: Map<string, Store>; local: Store | null; changed(): void
  cloud: { keepInOtherAccount(store: Store): void; reconsiderMove(): void }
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

/** The bots (and groups) this computer's host has, once the app has caught up with the host's events. */
export async function localBots(page: Page) {
  await exposeApp(page)
  const { rev } = await api<{ rev: number }>(page, 'hello', {})
  // A sandbox just started may not show its own computer yet: until it does, nothing has been read (-1).
  const read = () => page.evaluate(() => {
    const app = (window as unknown as { e2eApp(): App | undefined }).e2eApp()
    return app?.local ? { rev: app.local.rev, bots: [...app.local.bots.values()].map(({ id, name, lead, createdAt }) => ({ id, name, lead: Boolean(lead), createdAt })) } : { rev: -1, bots: [] }
  })
  await expect.poll(async () => (await read()).rev, { timeout: 60_000 }).toBeGreaterThanOrEqual(rev)
  return (await read()).bots
}

/** Adds or removes a stand-in second computer: this one under another id and name (one real computer is all a sandbox has). */
export async function standIn(page: Page, on: boolean) {
  await exposeApp(page)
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
  await exposeApp(page)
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
