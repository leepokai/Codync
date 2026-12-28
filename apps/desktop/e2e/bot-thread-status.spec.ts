import { test, expect, type Page } from '@playwright/test'
import { api, attach, openPage, standInAgent, withPrefs } from './sandbox.ts'

// Show bot threads' status (docs/design/notification-dots.md#show-bot-threads-status): off by default, a bot-started
// thread's row and its folded group's heading show no mark; on, they show its status, and it still never notifies.
// The stand-in agent `devin` (host/tests/fixtures/bin) fails a turn whose message has `[fail]`.

interface Task { id: string; status: string; origin?: string; dot?: string | null }

const group = (page: Page, name: string) => page.locator('aside.sidebar').getByRole('group', { name, exact: true })
const heading = (page: Page, name: string) => group(page, name).locator('.thread-section-toggle')
const run = (page: Page, name: string) => group(page, name).locator('[data-thread-row="Status check"]')
const threadsEntry = (page: Page) => page.locator('.nav-rail').getByRole('button', { name: 'Threads', exact: true })
const railDot = async (page: Page) => (await threadsEntry(page).locator('[data-dot]').count()) ? threadsEntry(page).locator('[data-dot]').getAttribute('data-dot') : null

/** "Show bot threads' status" in the Threads list's filter menu, opened. */
async function statusChoice(page: Page) {
  await page.locator('.computer-filter').first().click()
  return page.getByRole('menuitemradio', { name: "Show bot threads' status" })
}

test("a bot-started thread shows no status until Show bot threads' status is on, and never a dot", async () => {
  const { browser, page } = await attach()
  const name = `Bot status ${Date.now()}`
  let botId: string | undefined
  let was: boolean | undefined
  const restore = await withPrefs(page, { appLanguage: 'en', threadsGroup: 'bot', foldedThreadSections: [] })
  try {
    was = (await api<{ botThreadStatus?: boolean }>(page, 'hello', {})).botThreadStatus
    expect(was, 'the host keeps the switch').not.toBeUndefined()
    await api(page, 'setBotThreadStatus', { enabled: false })
    await standInAgent(page, 'devin')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'devin', connectors: [], skills: [], notify: false })
    botId = bot.id
    // A routine's run that fails: a thread the bot started.
    const { routine } = await api<{ routine: { id: string } }>(page, 'saveRoutine', { botId, name: 'Status check', instruction: '[fail] Report', triggers: [{ type: 'webhook' }] })
    await api(page, 'runRoutine', { botId, id: routine.id })
    await expect.poll(async () => (await api<{ bot: { work: Task[] } }>(page, 'updateBot', { id: botId })).bot.work[0], { timeout: 20_000 })
      .toMatchObject({ status: 'failed', origin: 'bot' })
    const before = await railDot(page)

    await openPage(page, 'Threads')
    // Off: the run is listed, with no mark; folded, its heading takes nothing from it.
    await expect(run(page, name)).toBeVisible()
    await expect(run(page, name).locator('.thread-mark > *')).toHaveCount(0)
    await heading(page, name).click()
    await expect(heading(page, name)).toHaveAttribute('aria-expanded', 'false')
    await expect(heading(page, name).locator('.thread-mark')).toHaveCount(0)

    // On, from this window's menu: the folded heading shows the coral mark, and so does the row once unfolded.
    const choice = await statusChoice(page)
    await expect(choice).toHaveAttribute('aria-checked', 'false')
    await expect(choice).toContainText('Working, needs-you and failed marks on threads your bots started')
    await choice.click()
    await expect(choice).toHaveAttribute('aria-checked', 'true')
    await page.keyboard.press('Escape')
    expect((await api<{ botThreadStatus?: boolean }>(page, 'hello', {})).botThreadStatus, 'kept by the host').toBe(true)
    await expect(heading(page, name).locator('[data-dot="failed"]')).toBeVisible()
    await heading(page, name).click()
    await expect(run(page, name).locator('[data-dot="failed"]')).not.toHaveAttribute('data-dimmed', /.*/)
    // Still no notification: the Threads rail's dot is what it was.
    expect(await railDot(page)).toBe(before)

    // Off from another device (straight to the host): this window follows without reconnecting.
    await api(page, 'setBotThreadStatus', { enabled: false })
    await expect(run(page, name).locator('.thread-mark > *')).toHaveCount(0)
    const again = await statusChoice(page)
    await expect(again).toHaveAttribute('aria-checked', 'false')
    await page.keyboard.press('Escape')
  } finally {
    if (was !== undefined) await api(page, 'setBotThreadStatus', { enabled: was }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await restore()
    await browser.close()
  }
})
