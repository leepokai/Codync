import { test, expect } from '@playwright/test'
import { api, attach, openDetails, showView, setPref } from './sandbox.ts'

test('automatic task handoffs keep a custom budget and explicit unlimited apart from concurrent threads', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  const name = `Task budget e2e ${Date.now()}`
  try {
    await setPref(page, 'appLanguage', 'en')
    await page.reload()
    const { bot } = await api<{ bot: { id: string; maxTaskHops: number | null; maxThreads: number | null } }>(page, 'createBot', {
      name, backend: 'kimi', connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    expect(bot.maxTaskHops).toBe(8)
    const saved = async () => (await api<{ bot: { maxTaskHops: number | null; maxThreads: number | null } }>(page, 'updateBot', { id: bot.id })).bot
    await page.locator('.roster-row', { hasText: name }).click()
    const panel = await openDetails(page, 'Settings')
    const input = panel.getByRole('spinbutton', { name: 'Automatic task handoffs', exact: true })
    await expect(input).toHaveValue('8')
    await input.fill('256')
    await expect.poll(async () => (await saved()).maxTaskHops).toBe(256)
    const unlimited = panel.getByRole('switch', { name: 'Unlimited automatic task handoffs', exact: true })
    await unlimited.click()
    await expect.poll(async () => (await saved()).maxTaskHops).toBeNull()
    await expect(input).toHaveCount(0)
    expect((await saved()).maxThreads).toBe(bot.maxThreads)
    await showView(panel, 'Details')
    await showView(panel, 'Settings')
    await expect(unlimited).toHaveAttribute('aria-checked', 'true')
    await unlimited.click()
    await expect(input).toHaveValue('8')
    await expect.poll(async () => (await saved()).maxTaskHops).toBe(8)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
