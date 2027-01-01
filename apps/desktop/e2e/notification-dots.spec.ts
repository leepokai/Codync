import { test, expect, type Locator, type Page } from '@playwright/test'
import { api, attach, openPage, standInAgent, withPrefs } from './sandbox.ts'

// One dot, no numbers (docs/design/notification-dots.md): the ink for unread, amber for needs you, coral for failed.
// Only threads the user started notify; one a bot started (a routine's run) shows its plain mark. The stand-in agent
// `devin` (host/tests/fixtures/bin) answers any message, and fails a turn whose message has `[fail]`.

type Dot = 'needsYou' | 'failed' | 'unread'
const ORDER: Dot[] = ['needsYou', 'failed', 'unread']
const top = (dots: (string | null)[]) => ORDER.find((d) => dots.includes(d)) ?? null

const threadsEntry = (page: Page) => page.locator('.nav-rail').getByRole('button', { name: 'Threads', exact: true })
const threadRow = (page: Page, title: string) => page.locator('aside.sidebar').locator(`[data-thread-row="${title}"]`)
const railDot = async (page: Page) => (await threadsEntry(page).locator('[data-dot]').count()) ? threadsEntry(page).locator('[data-dot]').getAttribute('data-dot') : null

/** What the rail's Threads dot is without the rows `mine` (the sandbox may hold other threads): the highest
 * undimmed dot on the other rows, those past Recent's Show more included. */
async function othersDot(page: Page, mine: string[]) {
  const more = page.locator('aside.sidebar').getByRole('button', { name: 'Show more', exact: true })
  if (await more.count()) await more.click()
  const dots = await page.locator('aside.sidebar [data-thread-row]').evaluateAll((rows, mine) => rows
    .filter((r) => !mine.includes(r.getAttribute('data-thread-row') ?? ''))
    .map((r) => r.querySelector('[data-dot]:not([data-dimmed])')?.getAttribute('data-dot') ?? null), mine)
  return top(dots)
}

/** Waits until the rail's Threads dot is the highest of `own` and the other rows' dots. The other rows are read again
 * on every try: threads an earlier spec left can still end (and gain a dot) while this one runs. */
async function railShows(page: Page, mine: string[], own: (Dot | null)[]) {
  await expect.poll(async () => {
    const want = top([await othersDot(page, mine), ...own])
    return (await railDot(page)) === want ? 'matches' : `rail ${await railDot(page)}, want ${want}`
  }).toBe('matches')
}

interface Started { botId: string; taskId: string }
interface Task { id: string; status: string; dot?: string | null; origin?: string }
const taskOf = async (page: Page, botId: string, taskId: string) =>
  (await api<{ bot: { work: Task[] } }>(page, 'updateBot', { id: botId })).bot.work.find((t) => t.id === taskId)

/** A thread without a bot on the stand-in, once it ended in `status`. */
async function plainThread(page: Page, text: string, status: string) {
  const started = await api<Started>(page, 'startThread', { text, setup: { backend: 'devin' } })
  await expect.poll(async () => (await taskOf(page, started.botId, started.taskId))?.status, { timeout: 20_000 }).toBe(status)
  return started
}

const dotOf = (row: Locator) => row.locator('.thread-mark [data-dot]')
/** A thread's title, semibold (600) where there is a dot, as a bot's name is. */
const titleOf = (page: Page, title: string) => threadRow(page, title).getByText(title, { exact: true })

test('a thread the user started shows the ink dot on its row and the rail until opened; a failed one coral, then dimmed', async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const replied = `Dots reply ${stamp}`
  const failed = `[fail] Dots fail ${stamp}`
  const started: Started[] = []
  // English labels, and one list of every thread, newest first.
  const restore = await withPrefs(page, { appLanguage: 'en', threadsGroup: 'none' })
  try {
    await standInAgent(page, 'devin')
    started.push(await plainThread(page, replied, 'done'))
    started.push(await plainThread(page, failed, 'failed'))
    expect((await taskOf(page, started[0]!.botId, started[0]!.taskId))?.origin).toBe('user')

    await openPage(page, 'Threads')
    // A row's one mark at its end is its dot: no number anywhere.
    await expect(dotOf(threadRow(page, replied))).toHaveAttribute('data-dot', 'unread')
    await expect(dotOf(threadRow(page, replied))).toHaveAttribute('aria-label', 'Unread')
    await expect(dotOf(threadRow(page, failed))).toHaveAttribute('data-dot', 'failed')
    await expect(dotOf(threadRow(page, failed))).not.toHaveAttribute('data-dimmed', /.*/)
    for (const title of [replied, failed]) await expect(titleOf(page, title)).toHaveCSS('font-weight', '600')
    await expect(threadsEntry(page).locator('.nav-rail-count')).toHaveCount(0)
    await railShows(page, [replied, failed], ['failed', 'unread'])

    // Opened, the reply is read: its dot goes, here and on the rail.
    await threadRow(page, replied).click()
    await expect(page.locator('.thread-chat')).toBeVisible()
    await expect(dotOf(threadRow(page, replied))).toHaveCount(0)
    await expect(titleOf(page, replied)).not.toHaveCSS('font-weight', '600')
    await expect.poll(async () => (await taskOf(page, started[0]!.botId, started[0]!.taskId))?.dot ?? null).toBe(null)

    // Opened, the failure is seen: its coral mark stays, dimmed, and leaves the rail.
    await threadRow(page, failed).click()
    await expect(dotOf(threadRow(page, failed))).toHaveAttribute('data-dimmed', 'true')
    await expect(dotOf(threadRow(page, failed))).toHaveAttribute('aria-label', 'Failed')
    await expect(titleOf(page, failed)).not.toHaveCSS('font-weight', '600')
    await railShows(page, [replied, failed], [])
  } finally {
    for (const { botId, taskId } of started) await api(page, 'dropWork', { botId, taskId }).catch(() => {})
    await restore()
    await browser.close()
  }
})

test("a routine's run never notifies: its row has no dot and the rail none of it; a bot's reply puts one dot on its row", async () => {
  const { browser, page } = await attach()
  const name = `Dots e2e ${Date.now()}`
  let botId: string | undefined
  const restore = await withPrefs(page, { appLanguage: 'en', threadsGroup: 'none' })
  try {
    await standInAgent(page, 'devin')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'devin', connectors: [], skills: [], notify: false })
    botId = bot.id

    // A bot's chat with a reply waiting: one ink dot at the row's end, no number.
    await api(page, 'send', { botId, text: 'hello' })
    const row = page.locator('[data-roster-row]').filter({ has: page.getByText(name, { exact: true }) })
    await expect(row.locator('[data-dot]')).toHaveAttribute('data-dot', 'unread')
    await expect(row.locator('[data-dot]')).toHaveText('')
    await expect(row.locator('.avatar-badge')).toHaveCount(0)
    await expect(page.locator('.nav-rail [data-page="bots"] [data-dot]')).toHaveCount(1)
    // Opened, it is read.
    await row.click()
    await expect(row.locator('[data-dot]')).toHaveCount(0)

    // A run of its routine is a thread the bot started: its plain mark, and nothing for the rail.
    const { routine } = await api<{ routine: { id: string } }>(page, 'saveRoutine', { botId, name: 'Dots check', instruction: 'Report', triggers: [{ type: 'webhook' }] })
    await api(page, 'runRoutine', { botId, id: routine.id })
    await expect.poll(async () => (await api<{ bot: { work: Task[] } }>(page, 'updateBot', { id: botId })).bot.work.find((t) => t.status === 'done')?.origin, { timeout: 20_000 }).toBe('bot')
    await openPage(page, 'Threads')
    const run = page.locator('aside.sidebar [data-thread-row="Dots check"]')
    await expect(run).toBeVisible()
    await expect(run.locator('[data-dot]')).toHaveCount(0)
    await railShows(page, ['Dots check'], [])
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await restore()
    await browser.close()
  }
})

test('a thread its panel covers is not read: a reply under the maximized panel keeps its dot until the thread shows again', async () => {
  const { browser, page } = await attach()
  const title = `Dots covered ${Date.now()}`
  let started: Started | undefined
  const restore = await withPrefs(page, { appLanguage: 'en', threadsGroup: 'none' })
  try {
    await standInAgent(page, 'devin')
    started = await plainThread(page, title, 'done')
    await openPage(page, 'Threads')
    await threadRow(page, title).click()
    await expect(dotOf(threadRow(page, title))).toHaveCount(0)

    // The panel over the whole thread: what the thread says now isn't seen.
    await page.getByRole('button', { name: 'Conversation details', exact: true }).click()
    const maximize = page.getByRole('button', { name: 'Maximize panel', exact: true })
    if (await maximize.count()) await maximize.click()
    await expect(page.locator('.thread-chat .conversation')).toHaveAttribute('inert', '')
    const { botId, taskId } = started
    await api(page, 'send', { botId, taskId, text: 'once more' })
    await expect.poll(async () => (await taskOf(page, botId, taskId))?.dot ?? null, { timeout: 20_000 }).toBe('unread')
    await expect(dotOf(threadRow(page, title))).toHaveAttribute('data-dot', 'unread')

    // Back in sight, it is read.
    await page.getByRole('button', { name: 'Conversation details', exact: true }).click()
    await expect.poll(async () => (await taskOf(page, botId, taskId))?.dot ?? null).toBe(null)
  } finally {
    if (started) await api(page, 'dropWork', { botId: started.botId, taskId: started.taskId }).catch(() => {})
    await restore()
    await browser.close()
  }
})

test('a chat its panel covers is not read: a reply under the maximized panel keeps its dot until the chat shows again', async () => {
  const { browser, page } = await attach()
  const name = `Dots covered chat ${Date.now()}`
  let botId: string | undefined
  const restore = await withPrefs(page, { appLanguage: 'en' })
  try {
    await standInAgent(page, 'devin')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'devin', connectors: [], skills: [], notify: false })
    botId = bot.id
    const row = page.locator('[data-roster-row]').filter({ has: page.getByText(name, { exact: true }) })
    await row.click()
    await expect(page.locator('.chat-view:not(.thread-chat)')).toBeVisible()

    // The panel over the whole conversation: the reply that comes now isn't seen.
    await page.getByRole('button', { name: 'Conversation details', exact: true }).click()
    const maximize = page.getByRole('button', { name: 'Maximize panel', exact: true })
    if (await maximize.count()) await maximize.click()
    await expect(page.locator('.chat-view:not(.thread-chat) > .conversation')).toHaveAttribute('inert', '')
    await api(page, 'send', { botId, text: 'hello' })
    await expect(row.locator('[data-dot]')).toHaveAttribute('data-dot', 'unread', { timeout: 20_000 })

    // Back in sight, it is read.
    await page.getByRole('button', { name: 'Conversation details', exact: true }).click()
    await expect(row.locator('[data-dot]')).toHaveCount(0)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await restore()
    await browser.close()
  }
})
