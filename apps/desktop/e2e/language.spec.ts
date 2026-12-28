import { test, expect } from '@playwright/test'
import { api, attach, echoBot, openGeneralSettings, rosterRow, withPrefs } from './sandbox.ts'

test('choosing Italiano translates the interface', async () => {
  const { browser, page } = await attach()
  try {
    // A sandbox keeps its window's settings between runs, and by default follows the computer's language: start in English.
    await page.evaluate(() => localStorage.setItem('appLanguage', JSON.stringify('en')))
    await page.reload()
    await openGeneralSettings(page)
    await page.locator('.choice-picker[title="English"]').click()
    await page.getByText('Italiano', { exact: true }).click()
    await expect(page.locator('.choice-picker[title="Italiano"]')).toBeVisible()
    await expect(page.getByText('Lingua app', { exact: true })).toBeVisible()
    await expect(page.getByText('App language', { exact: true })).toHaveCount(0)
  } finally {
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})

test("a group chat's row counts its bots in the app's language", async () => {
  const { browser, page } = await attach()
  const restore = await withPrefs(page, { appLanguage: 'zh-Hant' })
  const made: string[] = []
  try {
    const name = `Crew ${Date.now()}`
    for (const member of ['one', 'two']) made.push((await echoBot(page, `${name} ${member}`)).id)
    made.push((await api<{ bot: { id: string } }>(page, 'createBot', { name, kind: 'group', members: [...made] })).bot.id)
    await expect(rosterRow(page, name)).toContainText('2 個 Bot')
  } finally {
    for (const botId of made.reverse()) await api(page, 'deleteBot', { botId }).catch(() => {})
    await restore()
    await browser.close()
  }
})
