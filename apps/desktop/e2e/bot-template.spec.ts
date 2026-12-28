import { test, expect } from '@playwright/test'
import { api, attach, workBot } from './sandbox.ts'

test('Create template of an Unlimited bot keeps "maxThreads" : null, and a ceiling as its number', async () => {
  const { browser, page } = await attach()
  const name = `Template unlimited e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await workBot(page, name)).id
    await api(page, 'updateBot', { id: botId, maxThreads: null })
    await page.locator('.roster-row', { hasText: name }).click()
    await page.getByRole('button', { name: 'Conversation details', exact: true }).click()
    await page.getByRole('button', { name: 'Create template', exact: true }).first().click()
    const code = page.locator('.bot-template-code pre')
    await expect(code).toContainText('"maxThreads" : null')
    await page.keyboard.press('Escape')
    await expect(code).toHaveCount(0)

    await api(page, 'updateBot', { id: botId, maxThreads: 3 })
    await page.getByRole('button', { name: 'Create template', exact: true }).first().click()
    await expect(code).toContainText('"maxThreads" : 3')
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
