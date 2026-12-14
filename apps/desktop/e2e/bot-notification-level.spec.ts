import { test, expect } from '@playwright/test'
import { api, attach, openDetails, openPage, rosterRow } from './sandbox.ts'

type Bot = { notificationLevel?: string | null }

// A bot's own level overrides each device's; the host keeps it, and Follow device clears it again.
test("a bot's Notification level row saves its own level and goes back to following the device", async () => {
  const { browser, page } = await attach()
  const name = `Level e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'custom', command: 'true', connectors: [], skills: [], notify: true })
    botId = bot.id
    const level = async () => (await api<{ bot: Bot }>(page, 'updateBot', { id: bot.id })).bot.notificationLevel ?? null

    await openPage(page, 'Bots')
    await rosterRow(page, name).click()
    const details = await openDetails(page, 'Settings')
    const row = details.locator('.card-row', { hasText: 'Notification level' })
    await row.scrollIntoViewIfNeeded()
    const choose = async (from: string, to: string) => {
      await row.locator(`.choice-picker[title="${from}"]`).click()
      await page.getByRole('menuitemradio', { name: new RegExp(`^${to}`) }).click()
      await expect(row.locator(`.choice-picker[title="${to}"]`)).toBeVisible()
    }

    await choose('Follow device', 'Important')
    await expect.poll(level).toBe('important')
    await choose('Important', 'Follow device')
    await expect.poll(level).toBe(null)
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
