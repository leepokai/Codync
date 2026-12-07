import { test, expect } from '@playwright/test'
import { api, attach, claudeStatusline, openPage, withPrefs, withUsageShown, workBot } from './sandbox.ts'

type Work = { bot: { work: { id: string; title: string; status: string; plan?: { id: string; percent: number } }[] } }

test("a thread's ring in the window's bar shows its account's plan, the week until another window nears its limit, opens Usage on a click, and one without a reading shows none", async ({}, info) => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const name = `Usage ring e2e ${Date.now()}`
  const quietName = `No plan e2e ${Date.now()}`
  const task = 'Refactor the store'
  const quiet = 'Write the notes'
  const restore = await withPrefs(page, { listHidden: false, threadsGroup: 'bot' })
  // The rings read Claude Code's plan only while the Usage page shows it, whatever another spec left chosen.
  const restoreUsage = await withUsageShown(page, 'claude', true)
  const bots: string[] = []
  try {
    // A bot on Claude Code (the scripted agent standing in), whose plan the status line reads; one on a custom agent,
    // whose plan nothing reads.
    const botId = (await workBot(page, name, 'claude')).id
    bots.push(botId)
    const quietId = (await workBot(page, quietName)).id
    bots.push(quietId)
    await claudeStatusline(12, 42)
    await api(page, 'send', { botId, text: `ADD ${task}|CONTEXT:176000/200000` })
    await api(page, 'send', { botId: quietId, text: `ADD ${quiet}|Done` })
    const work = async (id: string) => (await api<Work>(page, 'updateBot', { id })).bot.work
    await expect.poll(async () => (await work(botId)).find((t) => t.title === task)?.status, { timeout: 60_000 }).toBe('done')
    await expect.poll(async () => (await work(quietId)).find((t) => t.title === quiet)?.status, { timeout: 60_000 }).toBe('done')
    expect((await work(botId))[0]?.plan).toMatchObject({ id: 'seven_day', percent: 42 })

    await openPage(page, 'Threads')
    const ring = page.locator('.window-bar-title [data-testid="thread-usage"]')
    await page.getByRole('group', { name }).locator(`[data-thread-row="${task}"]`).click()
    await expect(page.locator('.window-bar-title .window-bar-status')).toContainText('Done')
    await expect(ring).toHaveText('42')
    await expect(ring).toHaveAttribute('title', 'Weekly · 42% used\nContext 88% full · 176k of 200k tokens')
    await expect(ring).toHaveAttribute('data-level', 'low')

    // A click opens Usage, the phones' sheet: every window of the plan, then how full the conversation is; Escape closes it.
    await ring.click()
    const usage = page.getByRole('dialog', { name: 'Usage' })
    await expect(usage.getByTestId('thread-usage-plan')).toContainText('Claude Code plan')
    await expect(usage.getByTestId('thread-usage-plan')).toContainText('Weekly')
    await expect(usage.getByTestId('thread-usage-plan')).toContainText('42%')
    await expect(usage.getByTestId('thread-usage-plan')).toContainText('12%')
    await expect(usage.getByTestId('thread-usage-context')).toContainText('88% full')
    await expect(usage.getByTestId('thread-usage-context')).toContainText('176k of 200k tokens')
    await page.screenshot({ path: info.outputPath('thread-usage-panel.png') })
    await page.keyboard.press('Escape')
    await expect(usage).toHaveCount(0)

    // The five-hour window past the guard's 75% and fuller than the week: it is what stops the thread next.
    await claudeStatusline(91, 42)
    await expect(ring).toHaveText('91')
    await expect(ring).toHaveAttribute('data-level', 'near')
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      await page.screenshot({ path: info.outputPath(`thread-usage-${scheme}.png`) })
    }
    await page.emulateMedia({ colorScheme: null })
    await claudeStatusline(100, 42)
    await expect(ring).toHaveAttribute('data-level', 'exhausted')

    await page.getByRole('group', { name: quietName }).locator(`[data-thread-row="${quiet}"]`).click()
    await expect(page.locator('.window-bar-title')).toContainText(quiet)
    await expect(ring).toHaveCount(0)
  } finally {
    // The sandbox reads no plan of its own (`npm run dev -- --cdp`), so the full one posted above would stay: a low one
    // keeps later specs' Claude Code bots off the usage guard.
    await claudeStatusline(5, 5).catch(() => {})
    await page.emulateMedia({ colorScheme: null }).catch(() => {})
    await restore()
    await restoreUsage().catch(() => {})
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
