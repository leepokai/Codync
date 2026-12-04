import { test, expect } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { api, attach, openPage, sandbox, withPrefs, workBot } from './sandbox.ts'

type Work = { bot: { work: { id: string; title: string; status: string; plan?: { id: string; percent: number } }[] } }

/** Claude Code's status line on the sandbox host: what its five-hour and weekly windows have used, for an hour more. */
async function claudeUsage(fiveHour: number, weekly: number) {
  const { home, port } = sandbox()
  const resets_at = Math.floor(Date.now() / 1000) + 3600
  const res = await fetch(`http://127.0.0.1:${port}/ingest/statusline`, {
    method: 'POST',
    headers: { Authorization: `Bearer ${readFileSync(join(home, 'token'), 'utf8').trim()}` },
    body: JSON.stringify({
      rate_limits: { five_hour: { used_percentage: fiveHour, resets_at }, seven_day: { used_percentage: weekly, resets_at } },
    }),
  })
  expect(res.status).toBe(204)
}

test("a thread's ring in the window's bar shows its account's plan, the week until another window nears its limit, and one without a reading shows none", async ({}, info) => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const name = `Usage ring e2e ${Date.now()}`
  const quietName = `No plan e2e ${Date.now()}`
  const task = 'Refactor the store'
  const quiet = 'Write the notes'
  const restore = await withPrefs(page, { listHidden: false, threadsGroup: 'bot' })
  const bots: string[] = []
  try {
    // A bot on Claude Code (the scripted agent standing in), whose plan the status line reads; one on a custom agent,
    // whose plan nothing reads.
    const botId = (await workBot(page, name, 'claude')).id
    bots.push(botId)
    const quietId = (await workBot(page, quietName)).id
    bots.push(quietId)
    await claudeUsage(12, 42)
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

    // The five-hour window past the guard's 75% and fuller than the week: it is what stops the thread next.
    await claudeUsage(91, 42)
    await expect(ring).toHaveText('91')
    await expect(ring).toHaveAttribute('data-level', 'near')
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      await page.screenshot({ path: info.outputPath(`thread-usage-${scheme}.png`) })
    }
    await page.emulateMedia({ colorScheme: null })
    await claudeUsage(100, 42)
    await expect(ring).toHaveAttribute('data-level', 'exhausted')

    await page.getByRole('group', { name: quietName }).locator(`[data-thread-row="${quiet}"]`).click()
    await expect(page.locator('.window-bar-title')).toContainText(quiet)
    await expect(ring).toHaveCount(0)
  } finally {
    await page.emulateMedia({ colorScheme: null }).catch(() => {})
    await restore()
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
