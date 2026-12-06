import { test, expect } from '@playwright/test'
import { api, attach, botLimits as limits, echoBot, limitsCard, openDetails, useEnglish } from './sandbox.ts'

useEnglish()

// The bot's Limits → Work without you: Decline unanswered approvals is off and at 30 minutes until turned on; on, it
// shows "After" with its minutes, steps by 5 between 5 and 240, and saves `limits.approvalWait` (docs/features/usage-limits.md).
test('Decline unanswered approvals turns on, steps its minutes and saves limits.approvalWait', async () => {
  const { browser, page } = await attach()
  const name = `Approval wait e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    expect((await limits(page, botId))?.approvalWait).toEqual({ on: false, at: 30 })
    await page.locator('.roster-row', { hasText: name }).click()
    const details = await openDetails(page, 'Settings')
    const card = limitsCard(page, details)
    const decline = card.getByRole('switch').filter({ hasText: 'Decline unanswered approvals' })
    await decline.scrollIntoViewIfNeeded()
    await expect(decline).toContainText('An approval card nobody answers in this long is declined')
    await expect(decline).toHaveAttribute('aria-checked', 'false')
    const after = card.locator('.value-row', { hasText: /^After/ })
    await expect(after).toHaveCount(0)
    // The Limits card runs past the window: shoot the switch and its After row, scrolled into view.
    const shot = async (file: string) => {
      const last = (await after.count()) ? after : decline
      await last.scrollIntoViewIfNeeded()
      const top = await decline.boundingBox()
      const bottom = await last.boundingBox()
      if (!top || !bottom) throw new Error('the limit is not on screen')
      const clip = { x: top.x - 12, y: top.y - 12, width: top.width + 24, height: bottom.y + bottom.height - top.y + 24 }
      await page.screenshot({ path: `test-results/${file}.png`, animations: 'disabled', clip })
    }
    await shot('approval-wait-off')

    await decline.click()
    await expect(decline).toHaveAttribute('aria-checked', 'true')
    await expect(after.locator('.stepper-value')).toHaveText('30 min')
    await expect.poll(async () => (await limits(page, botId!))?.approvalWait).toEqual({ on: true, at: 30 })
    await shot('approval-wait-on')

    // A step is 5 minutes; the scale ends at 5.
    await after.getByRole('button', { name: 'Increase' }).click()
    await expect(after.locator('.stepper-value')).toHaveText('35 min')
    await expect.poll(async () => (await limits(page, botId!))?.approvalWait).toEqual({ on: true, at: 35 })
    for (let n = 0; n < 6; n++) await after.getByRole('button', { name: 'Decrease' }).click()
    await expect(after.locator('.stepper-value')).toHaveText('5 min')
    await expect(after.getByRole('button', { name: 'Decrease' })).toBeDisabled()
    await expect.poll(async () => (await limits(page, botId!))?.approvalWait).toEqual({ on: true, at: 5 })
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      await shot(`approval-wait-5min-${scheme}`)
    }
    await page.emulateMedia({ colorScheme: null })

    // Off again: the minutes stay for the next time it's turned on.
    await decline.click()
    await expect(decline).toHaveAttribute('aria-checked', 'false')
    await expect.poll(async () => (await limits(page, botId!))?.approvalWait).toEqual({ on: false, at: 5 })
  } finally {
    await page.emulateMedia({ colorScheme: null }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
