import { chromium, errors, expect, test, type Browser, type CDPSession, type Locator, type Page } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { DatabaseSync } from 'node:sqlite'
import { basename, dirname, join, resolve } from 'node:path'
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
// A scripted agent that publishes artifacts and sends files (host/tests/fixtures/artifact_agent.py).
const artifactAgent = join(root, 'host/tests/fixtures/artifact_agent.py')
// The stand-in agent CLIs a `--cdp` sandbox's host puts first on its search path (host/tests/fixtures/bin/README.md).
const standIns = join(root, 'host/tests/fixtures/bin')

/** The dev server's URL of the e2e module `file` (next to the specs), which the page can `import()`: Vite serves a file
 * outside the app at `/@fs/<absolute path>`, with forward slashes (`/@fs/D:/a/…` on Windows). */
export const e2eModule = (file: string) => `/@fs/${join(__dirname, file).replace(/\\/g, '/').replace(/^\//, '')}`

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

/** The sandbox host's bearer header, for its loopback API. */
export const hostAuth = () => ({ Authorization: `Bearer ${readFileSync(join(sandbox().home, 'token'), 'utf8').trim()}` })

/** The records of a JSON Lines log a scripted agent writes, none while it has written nothing (no file yet). Only lines
 * that end in a newline count: the agent opens the file before it writes, so a read in between finds it empty or a line
 * half written, which `JSON.parse` throws on, and a throw inside `expect.poll` ends the poll instead of retrying it. */
export function jsonLines<T = any>(path: string): T[] {
  if (!existsSync(path)) return []
  return readFileSync(path, 'utf8').split('\n').slice(0, -1).map((line) => JSON.parse(line) as T)
}

/** Runs `run` on the sandbox host's own store (its SQLite database), opened for it alone. The running host writes there
 * too: `run` waits its turn instead of failing with "database is locked". */
export function hostStore<T>(run: (db: DatabaseSync) => T): T {
  const db = new DatabaseSync(join(sandbox().home, 'codync.db'), { timeout: 10_000 })
  try {
    return run(db)
  } finally {
    db.close()
  }
}

/** Claude Code's status line on the sandbox host, for `loginProfile`'s session or the default login's: what its
 * five-hour (and weekly) windows have used, for an hour more. */
export async function claudeStatusline(fiveHour: number, weekly?: number, loginProfile?: string | null) {
  const { port } = sandbox()
  const resets_at = Math.floor(Date.now() / 1000) + 3600
  const rate_limits = { five_hour: { used_percentage: fiveHour, resets_at }, ...(weekly === undefined ? {} : { seven_day: { used_percentage: weekly, resets_at } }) }
  const res = await fetch(`http://127.0.0.1:${port}/ingest/statusline${loginProfile ? `?loginProfile=${loginProfile}` : ''}`, {
    method: 'POST',
    headers: hostAuth(),
    body: JSON.stringify({ rate_limits }),
  })
  expect(res.status).toBe(204)
}

/**
 * Sets whether the Usage page shows agent `id` (`setUsageShown`) and returns what puts back the sandbox's own choice: none
 * at all when it had made none, so the agent follows its bots again. Put back as an explicit value instead, a choice of
 * "off" taken while no bot ran the agent hid its rings from every later spec.
 */
export async function withUsageShown(page: Page, id: string, shown: boolean) {
  const key = `usage.shown.${id}`
  const before = hostStore((db) => (db.prepare('SELECT v FROM kv WHERE k = ?').get(key) as { v: string } | undefined)?.v ?? null)
  await api(page, 'setUsageShown', { id, shown })
  return async () => {
    if (before === null) hostStore((db) => db.prepare('DELETE FROM kv WHERE k = ?').run(key))
    else await api(page, 'setUsageShown', { id, shown: before === '1' })
    // A refresh lists the agents again, from the choice now in the store.
    await api(page, 'usage', { refresh: true })
  }
}

/** Runs `sql` on the sandbox's own local cloud (`npm run dev -- --local-cloud`, or a branch that changes cloud/). */
export function d1(sql: string): unknown[] {
  const out = execFileSync('npx', ['wrangler', 'd1', 'execute', 'DB', '--local', '--env', 'local', '--persist-to', join(sandbox().home, 'cloud/wrangler'), '--json', '--command', sql], { cwd: join(root, 'cloud'), encoding: 'utf8' })
  return (JSON.parse(out.slice(out.indexOf('['))) as { results: unknown[] }[]).flatMap((r) => r.results)
}

/** The note a frozen host leaves in the sandbox (its pid), so a spec stopped by its timeout before it thawed the host
 * doesn't leave it frozen for every later one: the next `attach()` thaws it. */
const frozenNote = () => join(sandbox().home, 'e2e-frozen-host')

/** The process listening on TCP `port`: `lsof`, or on Windows `netstat`'s owning PID column. */
function listener(port: number) {
  if (process.platform !== 'win32') return Number(execFileSync('lsof', ['-t', '-sTCP:LISTEN', `-iTCP:${port}`], { encoding: 'utf8' }).trim())
  // "  TCP    0.0.0.0:19300    0.0.0.0:0    LISTENING    4242"
  const row = execFileSync('netstat', ['-ano', '-p', 'TCP'], { encoding: 'utf8' })
    .split(/\r?\n/)
    .map((line) => line.trim().split(/\s+/))
    .find((cols) => cols[3] === 'LISTENING' && cols[1]?.endsWith(`:${port}`))
  if (!row) throw new Error(`Nothing listens on port ${port}.`)
  return Number(row[4])
}

/** The binary the sandbox host runs from, for a bot on one of Codync's own adapters (`agent-native`). Not on Windows. */
export function hostBinary() {
  const pid = listener(sandbox().port)
  if (process.platform === 'linux') return realpathSync(`/proc/${pid}/exe`)
  return execFileSync('ps', ['-o', 'comm=', '-p', String(pid)], { encoding: 'utf8' }).trim()
}

/**
 * Stops (`freeze`) or lets go on a process. Windows has no SIGSTOP: ntdll's NtSuspendProcess / NtResumeProcess do the
 * same for every thread of the process, called through PowerShell.
 */
function suspend(pid: number, freeze: boolean) {
  if (process.platform !== 'win32') return void process.kill(pid, freeze ? 'SIGSTOP' : 'SIGCONT')
  const call = freeze ? 'NtSuspendProcess' : 'NtResumeProcess'
  const script = `Add-Type -Namespace E2E -Name Nt -MemberDefinition '[DllImport("ntdll.dll")] public static extern int ${call}(IntPtr h);'
$status = [E2E.Nt]::${call}((Get-Process -Id ${pid} -ErrorAction Stop).Handle)
if ($status -ne 0) { throw "${call}: NTSTATUS $status" }`
  try {
    execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', script], { stdio: 'pipe' })
  } catch (error) {
    // The process is gone: Get-Process finds no such ID.
    if (!String((error as { stderr?: Buffer }).stderr ?? '').includes('Cannot find a process')) throw error
    throw Object.assign(new Error(`No process ${pid}`), { code: 'ESRCH' })
  }
}

/** Freezes the sandbox host, still connected and answering nothing, until the function it returns. */
export function freezeHost() {
  const pid = listener(sandbox().port)
  writeFileSync(frozenNote(), String(pid))
  suspend(pid, true)
  return thawHost
}

/** Lets a host `freezeHost` froze go on. */
function thawHost() {
  if (!existsSync(frozenNote())) return
  const pid = Number(readFileSync(frozenNote(), 'utf8'))
  rmSync(frozenNote(), { force: true })
  try {
    suspend(pid, false)
  } catch (error) {
    // The host it froze has gone since (the sandbox restarted): nothing to thaw.
    if ((error as NodeJS.ErrnoException).code !== 'ESRCH') throw error
  }
}

/** Connects to the sandbox app over the DevTools protocol and finds its main window, as it is: nothing set, nothing loaded. */
export async function connect(options: { timeout?: number } = {}): Promise<{ browser: Browser; page: Page }> {
  const { cdp } = sandbox()
  const browser = await chromium.connectOverCDP(`http://127.0.0.1:${cdp}`, options).catch(() => {
    throw new Error(`The sandbox app isn't listening on ${cdp}: start it with \`npm run dev -- --cdp\`.`)
  })
  const page = browser
    .contexts()
    .flatMap((context) => context.pages())
    .find((p) => !p.url().startsWith('devtools://'))
  if (page) return { browser, page }
  await browser.close()
  throw new Error('The sandbox app has no window open.')
}

/**
 * On CI's burn-in, slows the app down while this connection is open: each repeat of a test takes the next rate of
 * CODYNC_E2E_CPU_THROTTLE ("1,2,4"), since a race only shows at some speeds (docs/guides/test-stack/ci-jobs.md#burn-in). Not in
 * the run's global setup, which runs in no test.
 */
async function slowDown(page: Page) {
  const rates = process.env.CODYNC_E2E_CPU_THROTTLE?.split(',').map(Number).filter(Boolean) ?? []
  if (!rates.length || process.env.TEST_WORKER_INDEX === undefined) return
  const rate = rates[test.info().repeatEachIndex % rates.length]
  await (await page.context().newCDPSession(page)).send('Emulation.setCPUThrottlingRate', { rate })
}

/** Attaches to the sandbox app's main window, ready for a spec. */
export async function attach(): Promise<{ browser: Browser; page: Page }> {
  // A spec stopped by its timeout while the host was frozen never thawed it.
  thawHost()
  const { browser, page } = await connect()
  await slowDown(page)
  await setPref(page, 'githubStarAsk', { kind: 'done' }) // Its sheet would cover what a test clicks.
  await setPref(page, 'kofiAsk', { asked: 3, day: 0 }) // So would the Ko-fi invitation's, on a sandbox used for days.
  // A sandbox in no account (started without a Clerk test account, as a fork's CI run is) would open on the welcome: it goes on
  // without one, as its "Continue without an account" does. A signed-in sandbox clears it again (`useWelcomeGate`).
  await setPref(page, 'withoutAccount', true)
  // So would the ask to add a computer in no account, on a signed-in `--cloud` sandbox, and a Ko-fi invitation already up.
  for (const sheet of [page.getByRole('alertdialog'), page.getByRole('dialog', { name: 'Support Codync' })]) {
    const notNow = sheet.getByRole('button', { name: 'Not now' })
    if (await notNow.isVisible()) await notNow.click()
  }
  // A spec that failed or timed out may never have reached its own cleanup: a menu, model panel, sheet or sign-in it
  // left open would take every later spec's clicks, and a language it set (other than `useEnglish`'s) every later
  // spec's English text. Only then is the page loaded again, which closes them all.
  const otherLanguage = await page.evaluate(() => {
    const set = localStorage.getItem('appLanguage')
    if (set === null || set === JSON.stringify('en')) return false
    localStorage.removeItem('appLanguage')
    return true
  })
  if (otherLanguage || await page.locator(LEFT_OPEN).count()) {
    await page.reload()
    await expect(page.locator('.nav-rail')).toBeVisible({ timeout: 30_000 })
  }
  // A spec starts on the Bots page, whichever page the last one left open (on Bots itself the entry would fold the list).
  await page.evaluate(() => document.querySelector<HTMLElement>('.nav-rail [data-page="bots"]:not([aria-current])')?.click())
  return { browser, page }
}

/** What a spec opens and closes again itself: still open when the next one attaches, an earlier spec stopped midway. */
const LEFT_OPEN = ['[role="menu"]', '[role="dialog"]', '[role="alertdialog"]', '.model-picker', '.market-screen-header', '.setup-terminal-surface'].join(', ')

/** Sets a `pref` in the running window, which hears it as if another window had written it. */
export async function setPref(page: Page, key: string, value: unknown) {
  await page.evaluate(([key, value]) => {
    localStorage.setItem(key, value)
    window.dispatchEvent(new StorageEvent('storage', { key, newValue: value }))
  }, [key, JSON.stringify(value)] as const)
}

/** Runs the spec's tests with the app in English, putting back the sandbox's language after them. */
export function useEnglish() {
  test.beforeAll(async () => {
    const { browser, page } = await attach()
    await setPref(page, 'appLanguage', 'en')
    await page.reload()
    await browser.close()
  })
  test.afterAll(async () => {
    const { browser, page } = await attach()
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  })
}

/** Sets `prefs` for the test; the function it returns puts back what the sandbox had. */
export async function withPrefs(page: Page, prefs: Record<string, unknown>) {
  const restore = await keepPrefs(page, Object.keys(prefs))
  for (const [key, value] of Object.entries(prefs)) await setPref(page, key, value)
  return restore
}

/** Notes the sandbox's `keys` for a test that changes them through the app (a list option picked in its menu); the
 * function it returns puts them back. The sandbox keeps its prefs between runs, so a choice left behind changes every
 * later spec that relies on the default (Group by bot left by one broke plan-threads' folder grouping). */
export async function keepPrefs(page: Page, keys: string[]) {
  const saved = await page.evaluate((keys) => keys.map((key) => localStorage.getItem(key)), keys)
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

/** A bot on the scripted agent that publishes the artifact or sends the files a message names (`make-artifact`: one called
 * `Weekly report`), and ends each turn with `Done.`. */
export async function artifactBot(page: Page, name: string) {
  const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
    name, backend: 'custom', command: fixtureCommand(artifactAgent), connectors: [], skills: [], notify: false,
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

/** Why bot `botId`'s chat has no plan mode on this computer (`planUnavailable`: the OS sandbox can't hold its agent
 * there, as on a CI runner without one), or null where it has. */
export async function planUnavailable(page: Page, botId: string) {
  return (await api<{ bot: { planUnavailable?: { reason: string; text: string } | null } }>(page, 'updateBot', { id: botId })).bot.planUnavailable ?? null
}

/** Picks the `/` list's Plan in the chat's box where the bot has no plan mode: it shows `text` (the host's words) in
 * a dialog instead of filling in, and the dialog's OK closes it, leaving the draft as it was. */
export async function expectPlanUnavailable(page: Page, pick: () => Promise<void>, text: string) {
  const plan = page.getByRole('listbox', { name: 'Commands' }).getByRole('option', { name: /Plan/ })
  await expect(plan).toContainText('Not available here')
  const before = await page.locator('.composer:not(.thread-chat .composer) .composer-input').getAttribute('data-value')
  await pick()
  const dialog = page.getByRole('alertdialog')
  await expect(dialog).toContainText(text)
  await dialog.getByRole('button', { name: 'OK' }).click()
  await expect(dialog).toHaveCount(0)
  await expect(page.locator('.composer:not(.thread-chat .composer) .composer-input')).toHaveAttribute('data-value', before ?? '')
}

/** A task's row in `within`, not the row of a conversation named after it (`<bot> ⇄ <task>`): the bot's conversation
 * with its thread is listed under Threads too while the bot answers there. */
export const taskRow = (within: Locator, task: string) =>
  within.locator('.work-row[data-work-status]', { hasText: task }).filter({ hasNotText: '⇄' })

/** Has a `workBot` add the task `title`, whose thread works until it is stopped (`stopWork`), and waits for it. */
export async function holdTask(page: Page, botId: string, title: string) {
  await api(page, 'send', { botId, text: `ADD ${title}|HOLD:e2e` })
  await expect.poll(async () => (await api<{ bot: { work: { title: string }[] } }>(page, 'updateBot', { id: botId })).bot.work.some((t) => t.title === title)).toBe(true)
}

type LoginProfile = { id: string; kind: 'account' | 'apiKey'; name: string | null; signedIn: boolean; vars: string[] }
export type Agent = { id: string; name: string; path?: string | null; installed?: boolean; available?: boolean; curated?: boolean; defaultLogin?: boolean; loginProfiles?: LoginProfile[]; defaultLoginProfile?: { label?: string | null; name?: string | null }; agentMcp?: boolean }

/** The agents the sandbox host knows, as its `hello` lists them. */
export async function agents(page: Page) {
  return (await api<{ backends: Agent[] }>(page, 'hello', {})).backends
}

/** Why a spec that needs a stand-in agent skips itself on Windows. */
export const NO_STAND_INS = 'The stand-in agents are scripts: not on Windows.'

/** Whether the sandbox host runs `agent` from a stand-in script (docs/guides/test-stack/stand-ins.md). */
export const isStandIn = (agent: Agent) => agent.path === join(standIns, agent.id)

/** The agent `id`, which must be the sandbox's stand-in of that name: no real agent runs and no real account is touched. */
export async function standInAgent(page: Page, id: string) {
  // Their `#!` line starts them, which Windows doesn't read: `dev.mjs` leaves them out there.
  test.skip(process.platform === 'win32', NO_STAND_INS)
  const agent = (await agents(page)).find((b) => b.id === id)
  if (!agent || !isStandIn(agent)) throw new Error(`The sandbox host doesn't run the stand-in ${id}: start it with \`npm run dev -- --cdp\`.`)
  return agent
}

/** The login profiles the host has for the agent `id`. */
export async function loginProfilesOf(page: Page, id: string) {
  return (await agents(page)).find((b) => b.id === id)?.loginProfiles ?? []
}

/** The row of login profile `id` on its agent's Login profiles card. */
export const loginProfileRow = (page: Page, id: string) => page.locator(`.login-profile[data-login-profile="${id}"]`)

/** Opens one of the window's pages from its rail (Settings is the account's avatar). */
export async function openPage(page: Page, name: 'Bots' | 'Threads' | 'Computers' | 'Network' | 'Extensions' | 'Usage' | 'Settings') {
  const entry = page.locator('.nav-rail').getByRole('button', { name, exact: true })
  // The entry of the page already shown folds its list: only another page is clicked to.
  if ((await entry.getAttribute('aria-current')) !== 'page') await entry.click()
}

/** The page a rail entry other than Bots and Threads shows. */
export const appPage = (page: Page) => page.locator('.app-page')

/** The Bots list's row for the bot named `name`. */
export const rosterRow = (page: Page, name: string) =>
  page.locator('[data-roster-row]').filter({ has: page.getByText(name, { exact: true }) })

/**
 * Drags the Bots list's row titled `held` onto the one titled `target` with the pointer, as a person would. A reorder
 * slides the rows into place (`useSlide`, 420 ms): measured mid-slide, the pointer took the row sliding past instead,
 * so the drag waits for the list to hold still, with both rows on screen.
 */
export async function dragRow(page: Page, held: string, target: string) {
  const [from, to] = [held, target].map((title) => page.locator(`[data-roster-row][title="${title}"]`))
  await to!.scrollIntoViewIfNeeded()
  await from!.scrollIntoViewIfNeeded()
  await animationsDone(page.locator('[data-roster-row]'))
  const [a, b] = [(await from!.boundingBox())!, (await to!.boundingBox())!]
  await page.mouse.move(a.x + a.width / 2, a.y + a.height / 2)
  await page.mouse.down()
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 12 })
  await page.mouse.up()
}

/** Drags the resize handle `handle` (a list's or a panel's edge) by `dx`. */
export async function dragEdge(handle: Locator, dx: number) {
  const { mouse } = handle.page()
  const box = (await handle.boundingBox())!
  const [x, y] = [box.x + box.width / 2, box.y + 200]
  await mouse.move(x, y)
  await mouse.down()
  await mouse.move(x + dx, y, { steps: 8 })
  await mouse.up()
}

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
  await expect(loginProfileRow(page, id)).toContainText('New login profile')
  await expect(loginProfileRow(page, id)).toContainText('Not signed in')
  return id
}

/**
 * [`addAccount`], then signed in from its row as the user would (the stand-in's sign-in waits for Enter) and named
 * `label`: a signed-in login profile of the stand-in `agent`, whatever its default login reads. Returns its id.
 */
export async function signedInAccount(page: Page, agent: Agent, label: string, made: (id: string) => void) {
  const id = await addAccount(page, agent, made)
  const row = loginProfileRow(page, id)
  await row.getByRole('button', { name: 'Rename login profile' }).click()
  await page.getByRole('textbox', { name: 'Login profile name' }).fill(label)
  await page.getByRole('textbox', { name: 'Login profile name' }).press('Enter')
  await expect(row).toContainText(label)
  await row.getByRole('button', { name: 'Sign in' }).click()
  await finishStandInSignIn(page)
  await expect(row).toContainText('Signed in')
  return id
}

/** An API key login profile of agent `backend` on a made-up variable: the agent pickers list it, whatever this computer has.
 *  The window reads the agents when it connects, not when another client changes them, so it is loaded again. */
export async function keyedLogin(page: Page, backend: string, name: string) {
  const { loginProfile } = await api<{ loginProfile: LoginProfile }>(page, 'addLoginProfile', { backend, kind: 'apiKey' })
  await api(page, 'renameLoginProfile', { backend, loginProfile: loginProfile.id, name })
  await api(page, 'setLoginProfileKeys', { loginProfile: loginProfile.id, vars: { E2E_MADE_UP_KEY: 'made-up-e2e-value' } })
  await page.reload()
  return loginProfile.id
}

/** Two agents outside `chain` a fallback can run on, each with a login ([`keyedLogin`]): CI's computers have none of their
 *  own. Puts the made login profiles' ids in `made`, for the spec to drop. */
export async function twoMoreAgents(page: Page, chain: string[], made: string[]) {
  const more = (await agents(page)).filter((b) => b.available && !chain.includes(b.id)).slice(0, 2)
  for (const agent of more) made.push(await keyedLogin(page, agent.id, 'E2E key'))
}

/**
 * Signs in at the stand-in's prompt in the open sign-in terminal, then leaves it with Done. Enter goes in once the sheet
 * has settled with the terminal focused: pressed as the prompt first shows, while the sheet still opens, the key was
 * lost and the sign-in never finished.
 */
export async function finishStandInSignIn(page: Page) {
  const terminal = page.locator('.setup-terminal-surface')
  await expect(terminal).toContainText('press Enter to sign in')
  await animationsDone(page.locator('.modal-content'))
  const input = terminal.locator('.xterm-helper-textarea')
  await expect(input).toBeFocused()
  await input.press('Enter')
  await expect(terminal).toContainText('Signed in.')
  const done = page.getByRole('button', { name: 'Done' })
  await expect(done).toBeVisible()
  // A clean finish leaves the footer to Done alone, with no "Finished." line beside it.
  await expect(page.locator('.setup-terminal-status')).toHaveText('Done')
  await done.click()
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

/** The capsules in `transcript` that name `text`. A talk that is over and brought nothing there is behind a line of such
 * talks: opened when no capsule shows. */
export async function shownTalks(transcript: Locator, text: string): Promise<Locator> {
  const capsules = transcript.locator('.conversation-capsule', { hasText: text }).filter({ visible: true })
  await expect(async () => {
    if (await capsules.count()) return
    await transcript.locator('.fold-line-toggle[aria-expanded="false"]').last().click({ timeout: 500 })
    await expect(capsules.last()).toBeVisible({ timeout: 1000 })
  }).toPass({ timeout: 30_000 })
  return capsules
}

/** Opens the page of a talk in `transcript` that names `text`, by its first capsule or its last (`which`), which may
 * fold away as the talk ends. */
export async function openTalk(transcript: Locator, text: string, which: 'first' | 'last' = 'first') {
  await expect(async () => (await shownTalks(transcript, text))[which]().click({ timeout: 1000 })).toPass({ timeout: 30_000 })
}

/** Sends `text` from the open chat's composer (not the box of a thread open in the inspector). */
export async function typeMessage(page: Page, text: string) {
  const box = page.locator('.composer:not(.thread-chat .composer) .composer-input')
  await box.fill(text)
  await box.press('Enter')
}

/** The running turn's steps in the open chat, its working line unfolded (with thinking details on). */
export async function openSteps(page: Page): Promise<Locator> {
  const line = page.locator('.working').first()
  await line.locator('.working-toggle').click()
  return line.locator('.working-steps')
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

/** The settings row titled exactly `label` (its detail note doesn't count). */
export const valueRow = (page: Page, label: string) => page.locator('.value-row').filter({ has: page.getByText(label, { exact: true }) })

/** Picks `option` in the settings picker now showing `current`, within the row titled `row` when given: two rows can
 * show the same value (Notifications and Voice input shortcut both start "Off"). */
export async function pick(page: Page, current: string, option: string, row?: string) {
  const scope = row ? valueRow(page, row) : page
  await scope.locator(`.choice-picker[title="${current}"]`).click()
  await page.getByRole('menuitemradio', { name: option, exact: true }).click()
  await expect(scope.locator(`.choice-picker[title="${option}"]`)).toBeVisible()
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

/** Waits `count` frames of the page's rendering: what a style or media change needs to reach the screen. */
export async function frames(page: Page, count = 1) {
  await page.evaluate((count) => new Promise<void>((done) => {
    const next = (left: number) => (left ? requestAnimationFrame(() => next(left - 1)) : done())
    next(count)
  }), count)
}

/** Waits until the animations of the elements `locator` matches, and of what they hold, have finished (endless ones aside,
 * and those that follow a scroll position rather than time, like a scroller's blurred edges: none of these ever does).
 * One cancelled on the way (a slide that starts again from where it is) rejects its `finished` with an AbortError: the
 * one that took its place is waited for next. */
export async function animationsDone(locator: Locator) {
  await locator.evaluateAll(async (all) => {
    for (;;) {
      const running = all
        .flatMap((el) => el.getAnimations({ subtree: true }))
        .filter((a) => a.timeline === document.timeline && a.effect?.getTiming().iterations !== Infinity && a.playState !== 'finished')
      if (running.length === 0) return
      await Promise.all(running.map((a) => a.finished.catch(() => undefined)))
    }
  })
}

/** Opens Installed from the Extensions page and waits until it has slid in: a click on a row still moving can land on the
 * Remove button passing under it. */
export async function openInstalled(page: Page) {
  await appPage(page).locator('.market-installed').click()
  await expect(page.locator('.market-layer:not(.off-trailing) .market-installed-body')).toBeVisible()
  await animationsDone(page.locator('.market-stack'))
}

/** A PNG of the whole window. At a window size a test emulates, Chromium resizes the app's real window for each capture, and
 * on Linux such a capture now and then gets no frame and never returns, though the app goes on drawing. The next one finds
 * the size already set, comes at once and has it put back: a capture takes 0.1 s, so one that takes 5 s is taken again. */
async function windowPicture(page: Page) {
  const take = () => page.screenshot({ timeout: 5_000 })
  return take().catch((error) => {
    if (error instanceof errors.TimeoutError) return take()
    throw error
  })
}

/** The part of `target` the window shows, as a PNG in base64, cut out of a picture of the whole window. */
async function pictureOf(target: Locator) {
  const box = await target.boundingBox()
  if (!box) throw new Error('Nothing to shoot: the element is not on the page.')
  const page = target.page()
  const whole = (await windowPicture(page)).toString('base64')
  return page.evaluate(async ({ whole, box }) => {
    const bitmap = await createImageBitmap(new Blob([Uint8Array.from(atob(whole), (c) => c.charCodeAt(0))]))
    const scale = bitmap.width / innerWidth
    const left = Math.max(0, box.x), top = Math.max(0, box.y)
    const width = Math.min(innerWidth, box.x + box.width) - left, height = Math.min(innerHeight, box.y + box.height) - top
    const canvas = document.createElement('canvas')
    canvas.width = Math.round(width * scale)
    canvas.height = Math.round(height * scale)
    canvas.getContext('2d')!.drawImage(bitmap, -left * scale, -top * scale)
    return canvas.toDataURL('image/png').split(',')[1]!
  }, { whole, box })
}

/** Saves the part of `target` the window shows as a PNG at `path`. Use it, never `locator.screenshot()` or a `clip`: for a
 * picture of another size than the window Chromium resizes the page to it first, and a capture that then gets no frame
 * never returns and leaves the app at that size for every spec after it. */
export async function shoot(target: Locator, path: string) {
  await target.scrollIntoViewIfNeeded()
  const part = await pictureOf(target)
  mkdirSync(dirname(path), { recursive: true })
  writeFileSync(path, Buffer.from(part, 'base64'))
}

/** The least contrast (WCAG's, 1 to 21) a text or an icon in one color has with what the window shows behind it. */
export async function contrast(mark: Locator) {
  // It is hidden for the picture, which then has only its ground: the soft edges of letters are neither.
  const ink = await mark.evaluate((el: HTMLElement) => {
    el.style.visibility = 'hidden'
    return getComputedStyle(el).color
  })
  const ground = await pictureOf(mark)
  return mark.evaluate(async (el: HTMLElement, { ground, ink }) => {
    el.style.visibility = ''
    const bitmap = await createImageBitmap(new Blob([Uint8Array.from(atob(ground), (c) => c.charCodeAt(0))]))
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height + 1).getContext('2d')!
    canvas.drawImage(bitmap, 0, 0)
    canvas.fillStyle = ink
    canvas.fillRect(0, bitmap.height, 1, 1)
    /** The relative luminance of each pixel of `height` rows from `top`. */
    const lights = (top: number, width: number, height: number) => {
      const { data } = canvas.getImageData(0, top, width, height)
      const light = (value: number) => (value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4)
      return Array.from({ length: width * height }, (_, i) =>
        0.2126 * light(data[4 * i]! / 255) + 0.7152 * light(data[4 * i + 1]! / 255) + 0.0722 * light(data[4 * i + 2]! / 255))
    }
    const [own] = lights(bitmap.height, 1, 1) as [number]
    return lights(0, bitmap.width, bitmap.height).reduce((least, its) => Math.min(least, (Math.max(own, its) + 0.05) / (Math.min(own, its) + 0.05)), 21)
  }, { ground, ink })
}

/** Emulates a `width` × `height` window (layout only, not the OS window's bounds), then waits two painted frames for the
    app's resize observers to re-render, and for the list, which narrows and widens with the window, to stop sliding:
    Chromium gives a click on an embedded page that is still moving to the app around it. Only the list's own animations
    count: one inside it follows the scroll and never ends. Clear it with `Emulation.clearDeviceMetricsOverride` when the
    spec ends. */
export async function setViewport(cdp: CDPSession, width: number, height: number) {
  await cdp.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
  await cdp.send('Runtime.evaluate', {
    expression: `new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))).then(() =>
      Promise.allSettled(document.querySelector('.sidebar')?.getAnimations().map((a) => a.finished) ?? []))`,
    awaitPromise: true,
  })
}
