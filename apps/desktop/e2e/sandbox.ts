import { chromium, expect, type Browser, type CDPSession, type Locator, type Page } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { basename, join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { SANDBOX_PREFIX, sandboxName } from '../src/shared/dev-sandbox.ts'
import type { HostSnapshot } from '../src/shared/ipc.ts'

// Playwright loads specs as CommonJS here (the package has no "type": "module").
const root = resolve(__dirname, '../../..')
// A scripted agent whose turn waits until a steered message joins it (host/tests/fixtures/steer_agent.py).
const steerAgent = join(root, 'host/tests/fixtures/steer_agent.py')
// A scripted agent that answers each message with its text (host/tests/fixtures/mode_agent.py).
export const echoAgent = join(root, 'host/tests/fixtures/mode_agent.py')
// A scripted agent that puts tasks in its box and is the thread that works them (host/tests/fixtures/work_agent.py).
export const workAgent = join(root, 'host/tests/fixtures/work_agent.py')
// The stand-in agent CLIs a `--cdp` sandbox's host finds first on its PATH (host/tests/fixtures/bin/README.md).
const standIns = join(root, 'host/tests/fixtures/bin')

/** A scripted agent whose turn starts each of `calls` and stays on them until it is stopped. */
export const toolCallAgent = (calls: { kind: string; title: string }[]) => `import json,sys
def send(m): sys.stdout.write(json.dumps(m)+"\\n"); sys.stdout.flush()
def upd(u): send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":u}})
turn=[None]
for line in sys.stdin:
    m=json.loads(line)
    meth=m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":m["id"],"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":False}}})
    elif meth=="session/new": send({"jsonrpc":"2.0","id":m["id"],"result":{"sessionId":"s1"}})
    elif meth=="session/prompt":
        turn[0]=m["id"]
        for i,c in enumerate(json.loads(${JSON.stringify(JSON.stringify(calls))})):
            upd({"sessionUpdate":"tool_call","toolCallId":"t%d"%i,"title":c["title"],"kind":c["kind"],"status":"in_progress"})
    elif meth=="session/cancel" and turn[0] is not None: send({"jsonrpc":"2.0","id":turn[0],"result":{"stopReason":"cancelled"}})
`

/** This worktree's sandbox: its name, data folder, host port, DevTools port (`npm run dev -- --cdp` opens port + 10000) and whether it runs headless. */
export function sandbox() {
  const name = sandboxName(basename(root))
  const home = join(homedir(), SANDBOX_PREFIX + name)
  const record = join(home, 'sandbox.json')
  let port: number
  let headless: boolean
  try {
    ;({ port, headless = false } = JSON.parse(readFileSync(record, 'utf8')) as { port: number; headless?: boolean })
  } catch {
    throw new Error(`No sandbox for ${root}: run \`npm run dev -- --cdp\` in apps/desktop first.`)
  }
  return { name, home, port, cdp: port + 10000, headless }
}

/** Runs `sql` on the sandbox's own local cloud (`npm run dev -- --local-cloud`, or a branch that changes cloud/). */
export function d1(sql: string): unknown[] {
  const out = execFileSync('npx', ['wrangler', 'd1', 'execute', 'DB', '--local', '--env', 'local', '--persist-to', join(sandbox().home, 'cloud/wrangler'), '--json', '--command', sql], { cwd: join(root, 'cloud'), encoding: 'utf8' })
  return (JSON.parse(out.slice(out.indexOf('['))) as { results: unknown[] }[]).flatMap((r) => r.results)
}

/** Freezes the sandbox host, still connected and answering nothing, until the function it returns. Not on Windows. */
export function freezeHost() {
  const pid = Number(execFileSync('lsof', ['-t', '-sTCP:LISTEN', `-iTCP:${sandbox().port}`], { encoding: 'utf8' }).trim())
  process.kill(pid, 'SIGSTOP')
  return () => process.kill(pid, 'SIGCONT')
}

/** The process ID of the app `browser` is attached to (its main process). */
export async function appPid(browser: Browser) {
  const session = await browser.newBrowserCDPSession()
  const { processInfo } = await session.send('SystemInfo.getProcessInfo')
  await session.detach()
  const main = processInfo.find((p) => p.type === 'browser')
  if (!main) throw new Error('The attached app reported no main process.')
  return main.id
}

/** Attaches to the sandbox app's main window over the DevTools protocol. */
export async function attach(): Promise<{ browser: Browser; page: Page }> {
  const { cdp } = sandbox()
  const browser = await chromium.connectOverCDP(`http://127.0.0.1:${cdp}`).catch(() => {
    throw new Error(`The sandbox app isn't listening on ${cdp}: start it with \`npm run dev -- --cdp\`.`)
  })
  const page = browser
    .contexts()
    .flatMap((context) => context.pages())
    .find((p) => !p.url().startsWith('devtools://'))
  if (!page) throw new Error('The sandbox app has no window open.')
  await setPref(page, 'githubStarAsk', { kind: 'done' }) // Its sheet would cover what a test clicks.
  await setPref(page, 'kofiAsk', { asked: 3, day: 0 }) // So would the Ko-fi invitation's, on a sandbox used for days.
  // A sandbox in no account (started without a Clerk test account, as in CI) would open on the welcome: it goes on
  // without one, as its "Continue without an account" does. A signed-in sandbox clears it again (`useWelcomeGate`).
  await setPref(page, 'withoutAccount', true)
  // So would the ask to add a computer in no account, on a signed-in `--cloud` sandbox, and a Ko-fi invitation already up.
  for (const sheet of [page.getByRole('alertdialog'), page.getByRole('dialog', { name: 'Support Codync' })]) {
    const notNow = sheet.getByRole('button', { name: 'Not now' })
    if (await notNow.isVisible()) await notNow.click()
  }
  // A spec that failed or timed out may never have reached its own cleanup: a menu, model panel, sheet or sign-in it
  // left open would take every later spec's clicks. Only then is the page loaded again, which closes them all.
  if (await page.locator(LEFT_OPEN).count()) {
    await page.reload()
    await expect(page.locator('.nav-rail')).toBeVisible({ timeout: 30_000 })
  }
  // A spec starts on the Bots page, whichever page the last one left open (on Bots itself the entry would fold the list).
  await page.evaluate(() => document.querySelector<HTMLElement>('.nav-rail [data-page="bots"]:not([aria-current])')?.click())
  return { browser, page }
}

/** What a spec opens and closes again itself: still open when the next one attaches, an earlier spec stopped midway. */
const LEFT_OPEN = ['[role="menu"]', '[role="dialog"]', '[role="alertdialog"]', '.model-picker', '.market-screen-header', '.setup-terminal-surface'].join(', ')

/**
 * Whether this process may drive other apps through System Events (macOS Accessibility, granted per app in System
 * Settings › Privacy & Security › Accessibility). Without it `osascript` fails with -1719 / -25211 ("not allowed
 * assistive access"), so a spec that needs it skips with `ACCESSIBILITY_SKIP` instead of failing. Any other error is real.
 */
export function systemEventsAllowed(): boolean {
  if (process.platform !== 'darwin') return false
  try {
    // A process's windows are what the specs read, and what Accessibility guards (a process's name needs no grant).
    execFileSync('osascript', ['-e', 'tell application "System Events" to get count of windows of first process'], { encoding: 'utf8', stdio: 'pipe' })
    return true
  } catch (error) {
    const said = `${(error as { stderr?: string }).stderr ?? ''} ${(error as Error).message}`
    if (/-1719|-25211|assistive access/i.test(said)) return false
    throw error
  }
}

export const ACCESSIBILITY_SKIP = 'needs macOS Accessibility (System Events) for the process running Playwright: grant it in System Settings › Privacy & Security › Accessibility'

/** Sets a `pref` in the running window, which hears it as if another window had written it. */
export async function setPref(page: Page, key: string, value: unknown) {
  await page.evaluate(([key, value]) => {
    localStorage.setItem(key, value)
    window.dispatchEvent(new StorageEvent('storage', { key, newValue: value }))
  }, [key, JSON.stringify(value)] as const)
}

/** Sets `prefs` for the test; the function it returns puts back what the sandbox had. */
export async function withPrefs(page: Page, prefs: Record<string, unknown>) {
  const keys = Object.keys(prefs)
  const saved = await page.evaluate((keys) => keys.map((key) => localStorage.getItem(key)), keys)
  for (const key of keys) await setPref(page, key, prefs[key])
  return async () => {
    for (const [i, key] of keys.entries()) {
      await page.evaluate(([key, value]) => {
        if (value === null) localStorage.removeItem(key)
        else localStorage.setItem(key, value)
        window.dispatchEvent(new StorageEvent('storage', { key, newValue: value }))
      }, [key, saved[i] ?? null] as const).catch(() => {})
    }
  }
}

/** A bot on the scripted agent, which waits up to `seconds` for a steered message. */
export async function steerBot(page: Page, name: string, seconds: number) {
  const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
    name, backend: 'custom', command: `${fixtureCommand(steerAgent)} steer ${seconds}`, connectors: [], skills: [], notify: false,
  })
  return bot
}

/** A bot on the scripted agent that answers each message with `mode read-only · <the message>`, with `project` as its
 * default project when given. Its chat runs in the bot's own folder (`cwd`), where the agent logs its calls to calls.jsonl. */
export async function echoBot(page: Page, name: string, project?: string) {
  const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
    name, backend: 'custom', command: fixtureCommand(echoAgent), cwd: project, connectors: [], skills: [], notify: false,
  })
  return bot
}

/** A bot on the scripted agent that adds a task to its box for `ADD <title>|<brief>`; it asks before it acts. As
 * `backend` (an agent the host knows by name gets that agent's sign-in card when it needs one). */
export async function workBot(page: Page, name: string, backend = 'custom') {
  const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
    name, backend, command: fixtureCommand(workAgent), connectors: [], skills: [], notify: false,
  })
  await api(page, 'updateBot', { id: bot.id, mode: 'ask' })
  return bot
}

/** Has a `workBot` add the task `title`, whose thread works until it is stopped (`stopWork`), and waits for it. */
export async function holdTask(page: Page, botId: string, title: string) {
  await api(page, 'send', { botId, text: `ADD ${title}|HOLD:e2e` })
  await expect.poll(async () => (await api<{ bot: { work: { title: string }[] } }>(page, 'updateBot', { id: botId })).bot.work.some((t) => t.title === title)).toBe(true)
}

type LoginProfile = { id: string; kind: 'account' | 'apiKey'; name: string | null; signedIn: boolean; vars: string[] }
export type Agent = { id: string; name: string; path?: string | null; installed?: boolean; loginProfiles?: LoginProfile[]; defaultLoginProfile?: { label?: string | null } }

/** The agents the sandbox host knows, as its `hello` lists them. */
export async function agents(page: Page) {
  return (await api<{ backends: Agent[] }>(page, 'hello', {})).backends
}

/** The agent `id`, which must be the sandbox's stand-in of that name: no real agent runs and no real account is touched. */
export async function standInAgent(page: Page, id: string) {
  const agent = (await agents(page)).find((b) => b.id === id)
  if (agent?.path !== join(standIns, id)) throw new Error(`The sandbox host doesn't run the stand-in ${id}: start it with \`npm run dev -- --cdp\`.`)
  return agent
}

/** The login profiles the host has for the agent `id`. */
export async function loginProfilesOf(page: Page, id: string) {
  return (await agents(page)).find((b) => b.id === id)?.loginProfiles ?? []
}

/** Opens one of the window's pages from its rail (Settings is the account's avatar). */
export async function openPage(page: Page, name: 'Bots' | 'Threads' | 'Computers' | 'Network' | 'Extensions' | 'Usage' | 'Settings') {
  const entry = page.locator('.nav-rail').getByRole('button', { name, exact: true })
  // The entry of the page already shown folds its list: only another page is clicked to.
  if ((await entry.getAttribute('aria-current')) !== 'page') await entry.click()
}

/** The page a rail entry other than Bots and Threads shows. */
export const appPage = (page: Page) => page.locator('.app-page')

/** The side panel shown (a hidden one stays in the page, inert). */
export const sidePanel = (page: Page) => page.locator('.side-panel:not([inert])').filter({ visible: true })

/** Shows `view` (its name, in the app's language) in the first pane of the details panel `panel`: its tab when the
 * pane has one, else picked from the pane's chooser, as a new panel opens on its chooser alone and the layout is shared
 * by every bot (docs/design/ui-conventions.md). */
export async function showView(panel: Locator, view: string) {
  const pane = panel.locator('.panel-pane').first()
  const tab = pane.getByRole('tab', { name: view, exact: true })
  const choice = pane.locator('.panel-choice', { hasText: view })
  await expect(pane.locator('.panel-tabs-row')).toBeAttached()
  if (!(await tab.count())) {
    if (!(await choice.isVisible())) await pane.locator('.panel-tabs-row + button').click()
    await choice.click()
  }
  await tab.click()
  await expect(tab).toHaveAttribute('aria-selected', 'true')
}

/** Opens the details panel beside the chat shown, unless it is open already (the title toggles it), on `view`. */
export async function openDetails(page: Page, view: string) {
  const panel = page.locator('.details-panel')
  if (!(await panel.isVisible())) await page.locator('.title-pill').click()
  await showView(panel, view)
  return panel
}

/** Extensions' Login profiles tab, at the agent's card. */
export async function openLoginProfiles(page: Page, agent: { id: string }) {
  await openPage(page, 'Extensions')
  await page.getByRole('tab', { name: 'Login profiles' }).click()
  const card = page.locator(`[data-agent="${agent.id}"]`)
  await card.scrollIntoViewIfNeeded()
  return card
}

/**
 * Add account on the agent's Login profiles card: its sign-in opens in a terminal, and leaving it signs nothing in.
 * Returns the new login profile's id, with the card showing its "New login profile" row; `made` hears the id as soon as the host has
 * it, so a test that fails later still removes it.
 */
export async function addAccount(page: Page, agent: Agent, made: (id: string) => void) {
  const before = new Set((await loginProfilesOf(page, agent.id)).map((p) => p.id))
  const card = await openLoginProfiles(page, agent)
  await card.getByRole('button', { name: /Add account/ }).click()
  await expect(page.locator('.market-screen-title', { hasText: `Sign in to ${agent.name}` })).toBeVisible()
  await expect(page.locator('.setup-terminal-surface')).toBeVisible()
  let id: string | undefined
  await expect.poll(async () => (id = (await loginProfilesOf(page, agent.id)).find((p) => !before.has(p.id))?.id)).toBeTruthy()
  if (!id) throw new Error('Add account made no login profile.')
  made(id)
  await signInBack(page).click()
  await expect(card.locator('.login-profile', { hasText: 'New login profile' })).toContainText('Not signed in')
  return id
}

/**
 * [`addAccount`], then signed in from its row as the user would (the stand-in's sign-in waits for Enter) and named
 * `label`: a signed-in login profile of the stand-in `agent`, whatever its default login reads. Returns its id.
 */
export async function signedInAccount(page: Page, agent: Agent, label: string, made: (id: string) => void) {
  const id = await addAccount(page, agent, made)
  const card = page.locator(`[data-agent="${agent.id}"]`)
  await card.locator('.login-profile', { hasText: 'New login profile' }).getByRole('button', { name: 'Rename login profile' }).click()
  await page.getByRole('textbox', { name: 'Login profile name' }).fill(label)
  await page.getByRole('textbox', { name: 'Login profile name' }).press('Enter')
  const row = card.locator('.login-profile', { hasText: label })
  await row.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.locator('.setup-terminal-surface')).toContainText('press Enter to sign in')
  await page.keyboard.press('Enter')
  await page.getByRole('button', { name: 'Done' }).click()
  await expect(row).toContainText('Signed in')
  return id
}

/**
 * Removes a login profile a test made, once nothing holds it: a sign-in sheet still open is left first (its Back ends
 * the sign-in's terminal), and the host refuses while an agent on it or its sign-in still runs ("Try again once it's
 * done"), so it is asked until it agrees. Left behind, the profile would fail the next run's `addAccount`.
 */
export async function dropLoginProfile(page: Page, id: string) {
  const back = signInBack(page)
  if (await back.isVisible()) await back.click()
  await expect(page.locator('.setup-terminal-surface')).toHaveCount(0)
  await expect(() => api(page, 'removeLoginProfile', { loginProfile: id })).toPass({ timeout: 20_000 })
}

/** The Back button of an open sign-in sheet. */
const signInBack = (page: Page) => page.locator('.market-screen-header').getByRole('button', { name: 'Back' })

/** Sends `text` from the open chat's composer (not the box of a thread open in the inspector). */
export async function typeMessage(page: Page, text: string) {
  const box = page.locator('.composer:not(.thread-chat .composer) .composer-input')
  await box.fill(text)
  await box.press('Enter')
}

/** Opens Settings from the rail, on its General page. */
export async function openGeneralSettings(page: Page) {
  await openPage(page, 'Settings')
  await page.locator('.settings-item', { hasText: 'General' }).click()
}

/** Settings › Voice chat. */
export async function openVoiceSettings(page: Page) {
  await openGeneralSettings(page)
  await page.locator('.settings-item', { hasText: 'Voice chat' }).click()
}

/** Picks `option` in the settings picker now showing `current`. */
export async function pick(page: Page, current: string, option: string) {
  await page.locator(`.choice-picker[title="${current}"]`).click()
  await page.getByRole('menuitemradio', { name: option, exact: true }).click()
  await expect(page.locator(`.choice-picker[title="${option}"]`)).toBeVisible()
}

type Host = {
  snapshot(): Promise<HostSnapshot>
  call(baseURL: string, token: string, method: string, body: unknown, timeoutMs: number): Promise<unknown>
}

/** POST /api/<method> on the sandbox host, through the bridge the renderer uses. */
export function api<T>(page: Page, method: string, body: unknown): Promise<T> {
  return page.evaluate(async ([method, body]) => {
    const host = (window as unknown as { codync: { host: Host } }).codync.host
    const local = (await host.snapshot()).local
    if (!local) throw new Error('The sandbox host has not answered yet.')
    return host.call(local.baseURL, local.token, method, body, 30_000)
  }, [method, body] as const) as Promise<T>
}

type Store = { computer: { id: string }; hostName: string; rev: number; bots: Map<string, { id: string; name: string; lead?: boolean }> }
type App = { computers: { id: string }[]; stores: Map<string, Store>; local: Store | null; changed(): void }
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
    return app?.local ? { rev: app.local.rev, bots: [...app.local.bots.values()].map(({ id, name, lead }) => ({ id, name, lead: Boolean(lead) })) } : { rev: -1, bots: [] }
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

/** Emulates a `width` × `height` window (layout only, not the OS window's bounds), then waits `settleMs` for the app's
    resize observers to re-render. Clear it with `Emulation.clearDeviceMetricsOverride` when the spec ends. */
export async function setViewport(cdp: CDPSession, width: number, height: number, settleMs = 250) {
  await cdp.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
  await new Promise((done) => setTimeout(done, settleMs))
}
