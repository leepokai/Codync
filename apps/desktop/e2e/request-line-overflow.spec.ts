import { test, expect, type Locator } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, setViewport } from './sandbox.ts'

// A scripted agent that asks `ASK:N` folder trusts in a row, each answer named with a long unbroken path
// (host/tests/fixtures/long_outcome_agent.py).
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/long_outcome_agent.py')

/** Where a settled request's line, its outcome and its chevron end, and whether anything runs out of the line. */
const measure = (line: Locator) =>
  line.evaluate((row) => {
    const end = row.querySelector('.request-line-end')!
    const chevron = row.querySelector('.disclosure-chevron')!.getBoundingClientRect()
    return {
      rowRight: row.getBoundingClientRect().right,
      endRight: end.getBoundingClientRect().right,
      chevronLeft: chevron.left,
      chevronRight: chevron.right,
      endTruncated: end.scrollWidth > end.clientWidth,
      rowOverflows: row.scrollWidth > row.clientWidth,
    }
  })

for (const { kind, asks, rowText } of [
  { kind: 'single', asks: 1, rowText: 'Trust' },
  { kind: 'grouped', asks: 2, rowText: '· 2' },
]) {
  test(`a long outcome on a ${kind} settled approval ends with an ellipsis before its chevron`, async () => {
    const { browser, page } = await attach()
    const cdp = await page.context().newCDPSession(page)
    let botId: string | undefined
    try {
      await setViewport(cdp, 760, 700)
      const name = `Request line ${kind} e2e ${Date.now()}`
      const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
        name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false, mode: 'ask',
      })
      botId = bot.id
      await page.locator('.roster-row', { hasText: name }).click()
      await api(page, 'send', { botId, text: `ASK:${asks}` })

      // Each answer folds its card; the next request's card comes after it.
      for (let n = 0; n < asks; n++) {
        const answer = await page.locator('.permission-card .approval-answer').first().elementHandle()
        await answer!.click()
        await answer!.waitForElementState('hidden')
      }
      await expect(page.locator('.chat-row', { hasText: 'done' })).toBeVisible()

      const line = page.locator('.request-line', { hasText: rowText }).last()
      await expect(line).toContainText('Yes, trust')
      const box = await measure(line)
      expect(box.rowOverflows, 'nothing runs out of the line').toBe(false)
      expect(box.chevronRight, 'the chevron stays in the line').toBeLessThanOrEqual(box.rowRight + 0.5)
      expect(box.endRight, 'the outcome ends before the chevron').toBeLessThanOrEqual(box.chevronLeft)
      expect(box.endTruncated, 'the outcome ends with an ellipsis').toBe(true)
      await page.screenshot({ path: test.info().outputPath(`request-line-${kind}.png`) })

      // The line still opens what was asked.
      await line.click()
      await expect(line).toHaveAttribute('aria-expanded', 'true')
    } finally {
      if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
      await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
      await browser.close()
    }
  })
}
