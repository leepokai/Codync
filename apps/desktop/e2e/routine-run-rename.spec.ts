import { test, expect, type Page } from '@playwright/test'
import { showOlderHost } from './app-model.ts'
import { api, attach, openPage, withPrefs, workBot } from './sandbox.ts'

// Rename in a thread's menu (docs/features/work.md): a routine's run has it only where the host renames one
// (`hello.routineRunsTalk`, from 2.63.0). An older host refused it, so there the menu offered what always failed (#1013).

interface Task { title: string; status: string; thread?: string }

const item = (page: Page, title: string) =>
  page.locator('aside.sidebar .thread-item', { has: page.locator(`[data-thread-row="${title}"]`) })
// The open menu: one just closed fades out beside it for a moment.
const menu = (page: Page) => page.locator('.anchored-panel[data-open]').getByRole('menu')

/** What the thread `title`'s menu offers, which it leaves closed. */
async function offered(page: Page, title: string) {
  await item(page, title).click({ button: 'right' })
  await expect(menu(page).getByRole('menuitem', { name: 'Copy title' })).toBeVisible()
  const titles = await menu(page).getByRole('menuitem').allTextContents()
  await page.keyboard.press('Escape')
  await expect(menu(page)).toHaveCount(0)
  return titles
}

test("a routine's run has Rename only where the host renames it, the user's own thread on an older host too", async () => {
  const { browser, page } = await attach()
  const restore = await withPrefs(page, { appLanguage: 'en', threadsGroup: 'bot', foldedThreadSections: [] })
  const stamp = Date.now()
  const [own, run] = [`Own ${stamp}`, `Digest ${stamp}`]
  let botId: string | undefined
  try {
    botId = (await workBot(page, `Run rename e2e ${stamp}`)).id
    await api(page, 'startThread', { botId, text: own })
    const { routine } = await api<{ routine: { id: string } }>(page, 'saveRoutine', { botId, name: run, instruction: 'Report', triggers: [{ type: 'webhook' }] })
    await api(page, 'runRoutine', { botId, id: routine.id })
    const work = async () => (await api<{ bot: { work: Task[] } }>(page, 'updateBot', { id: botId })).bot.work
    await expect.poll(async () => (await work()).filter((t) => t.thread && t.status === 'done').map((t) => t.title).sort(), { timeout: 30_000 }).toEqual([run, own].sort())

    await openPage(page, 'Threads')
    const all = await offered(page, run)
    expect(all.slice(0, 2)).toEqual(['Open thread', 'Rename'])
    expect((await offered(page, own)).slice(0, 2)).toEqual(['Open thread', 'Rename'])

    await showOlderHost(page, ['routineRunsTalk'])
    expect(await offered(page, run), 'only Rename is gone').toEqual(all.filter((title) => title !== 'Rename'))
    expect((await offered(page, own)).slice(0, 2)).toEqual(['Open thread', 'Rename'])
  } finally {
    await restore()
    // What the host says again.
    await page.reload().catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
