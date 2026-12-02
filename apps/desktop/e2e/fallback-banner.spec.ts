import { test, expect } from '@playwright/test'
import { signedOutBot } from './fallback-bot.ts'
import { api, attach, openDetails } from './sandbox.ts'

// #444: a bot whose own agent is signed out says so on its Agent card, not that it waits for a usage reset.
test('the Agent card says the own agent is signed out while a fallback answers', async () => {
  const { browser, page } = await attach()
  const name = `Fallback banner e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await signedOutBot(page, name)
    await page.locator('.roster-row', { hasText: name }).click()
    await openDetails(page, 'Settings')
    const banner = page.locator('.details-panel').getByText(/^Using Codex /)
    await expect(banner).toHaveText('Using Codex while Kimi Code is signed out')
    await expect(banner).not.toContainText('resets')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// #461: the banner and the own agent's rest line read in the app's language, with the names put in after.
test('the fallback banner and rest line follow the app language', async () => {
  const { browser, page } = await attach()
  const name = `Fallback banner zh e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await signedOutBot(page, name)
    await page.evaluate(() => localStorage.setItem('appLanguage', JSON.stringify('zh-Hant')))
    await page.reload()
    await page.locator('.roster-row', { hasText: name }).click()
    const panel = await openDetails(page, '設定')
    await expect(panel.locator('.fallback-switch-back').locator('..')).toContainText('正在使用 Codex，Kimi Code 已登出')
    await panel.locator('.model-picker-field').first().click()
    await expect(page.locator('.model-picker').getByText(/^休息到 /)).toBeVisible()
    await expect(page.getByText(/^Resting until /)).toHaveCount(0)
  } finally {
    await page.evaluate(() => localStorage.removeItem('appLanguage')).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.reload().catch(() => {})
    await browser.close()
  }
})
