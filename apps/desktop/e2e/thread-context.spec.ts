import { test, expect } from '@playwright/test'
import { api, attach, openPage, withPrefs, workBot } from './sandbox.ts'

type Work = { bot: { work: { id: string; title: string; status: string; context?: { used: number; size: number } }[] } }

test("a thread whose agent reports its context shows the ring in the window's bar, and one that doesn't shows none", async ({}, info) => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const name = `Context ring e2e ${Date.now()}`
  const full = 'Refactor the store'
  const quiet = 'Write the notes'
  const restore = await withPrefs(page, { listHidden: false, threadsGroup: 'bot' })
  let botId: string | undefined
  try {
    botId = (await workBot(page, name)).id
    // The fixture agent reports 176k of a 200k window for the first (`usage_update`), nothing for the second.
    await api(page, 'send', { botId, text: `ADD ${full}|CONTEXT:176000/200000` })
    await api(page, 'send', { botId, text: `ADD ${quiet}|Done` })
    const work = async () => (await api<Work>(page, 'updateBot', { id: botId })).bot.work
    await expect.poll(async () => (await work()).filter((t) => t.status === 'done').length, { timeout: 60_000 }).toBe(2)
    expect((await work()).find((t) => t.title === full)?.context).toEqual({ used: 176_000, size: 200_000 })

    await openPage(page, 'Threads')
    const group = page.getByRole('group', { name })
    const ring = page.locator('.window-bar-title [data-testid="thread-usage"]')
    await group.locator(`[data-thread-row="${full}"]`).click()
    await expect(page.locator('.window-bar-title .window-bar-status')).toContainText('Done')
    await expect(ring).toHaveText('88')
    await expect(ring).toHaveAttribute('title', '88% full · 176k of 200k tokens')
    await expect(ring).toHaveAttribute('data-near-full', 'true')
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      await page.screenshot({ path: info.outputPath(`thread-context-${scheme}.png`) })
    }
    await page.emulateMedia({ colorScheme: null })

    await group.locator(`[data-thread-row="${quiet}"]`).click()
    await expect(page.locator('.window-bar-title')).toContainText(quiet)
    await expect(ring).toHaveCount(0)
  } finally {
    await page.emulateMedia({ colorScheme: null }).catch(() => {})
    await restore()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
