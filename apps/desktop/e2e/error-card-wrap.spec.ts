import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { agent } from './fallback-bot.ts'
import { api, attach, rosterRow, sandbox, setViewport } from './sandbox.ts'

test('an unbroken error stays readable inside a narrow chat card', async () => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  let botId: string | undefined
  try {
    await setViewport(cdp, 760, 700)
    const name = `Error wrap e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: agent('primary'), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    const word = 'Q'.repeat(320)
    writeFileSync(join(sandbox().home, 'bots', bot.id, 'workspace', 'primary.error.json'), JSON.stringify({ code: -32603, message: word }))
    await rosterRow(page, name).click()
    await api(page, 'send', { botId, text: 'Check the build' })
    const card = page.locator('.chat-notice-error', { hasText: word })
    await expect(card).toBeVisible()
    await card.screenshot({ path: 'test-results/error-card.png' })
    expect(await card.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await browser.close()
  }
})
