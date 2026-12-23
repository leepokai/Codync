import { test, expect, type Locator } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, rosterRow, setViewport } from './sandbox.ts'

// A scripted agent that asks `ASK:N` folder trusts in a row, each answer named with a long unbroken path
// (host/tests/fixtures/long_outcome_agent.py).
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/long_outcome_agent.py')

/** Where a settled request's words and ending stop and its chevron starts, and whether anything runs out of the line. */
const measure = (line: Locator) =>
  line.evaluate((row) => {
    const right = (selector: string) => row.querySelector(selector)!.getBoundingClientRect().right
    const words = row.querySelector('.request-line-words')!
    return {
      wordsRight: right('.request-line-words'),
      endLeft: row.querySelector('.request-line-end')!.getBoundingClientRect().left,
      endRight: right('.request-line-end'),
      chevronLeft: row.querySelector('.disclosure-chevron')!.getBoundingClientRect().left,
      wordsCut: words.scrollWidth > words.clientWidth,
      rowOverflows: row.scrollWidth > row.clientWidth,
    }
  })

for (const { kind, asks } of [{ kind: 'single', asks: 1 }, { kind: 'grouped', asks: 2 }]) {
  test(`a ${kind} settled approval with long words and a long answer keeps its line and its caption inside the chat`, async () => {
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
      await rosterRow(page, name).click()
      await api(page, 'send', { botId, text: `ASK:${asks}` })

      // Each answer folds its card; the next request's card comes after it.
      for (let n = 0; n < asks; n++) {
        const answer = await page.locator('.permission-card .approval-answer').first().elementHandle()
        await answer!.click()
        await answer!.waitForElementState('hidden')
      }
      await expect(page.locator('.chat-row', { hasText: 'done' })).toBeVisible()

      if (asks > 1) {
        const run = page.locator('.request-line').first()
        await expect(run).toHaveText(`Used ${asks} tools${asks} always allowed`)
        await run.click()
      }
      const line = page.locator('.request-line', { hasText: 'Trust' }).last()
      await expect(line).toContainText('Always allowed')
      const box = await measure(line)
      expect(box.rowOverflows, 'nothing runs out of the line').toBe(false)
      expect(box.wordsCut, 'its words end with an ellipsis').toBe(true)
      expect(box.wordsRight, 'before how it ended').toBeLessThanOrEqual(box.endLeft)
      expect(box.endRight, 'which ends before the chevron').toBeLessThanOrEqual(box.chevronLeft)
      await page.screenshot({ path: test.info().outputPath(`request-line-${kind}.png`) })

      // Opened, the answer's own words wrap.
      await line.click()
      await expect(line).toHaveAttribute('aria-expanded', 'true')
      const caption = page.locator('.request-caption').last()
      await expect(caption).toContainText('Yes, trust')
      expect(await caption.evaluate((el) => el.scrollWidth > el.clientWidth), 'nothing runs out of the caption').toBe(false)
    } finally {
      if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
      await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
      await browser.close()
    }
  })
}
