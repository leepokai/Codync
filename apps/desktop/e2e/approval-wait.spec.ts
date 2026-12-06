import { test, expect, type Page } from '@playwright/test'
import { api, attach, echoBot, openDetails, useEnglish } from './sandbox.ts'

useEnglish()

type Limits = Record<string, { on: boolean; at: number }>
const limits = async (page: Page, botId: string) => (await api<{ bot: { limits?: Limits } }>(page, 'updateBot', { id: botId })).bot.limits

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
    const card = details.locator('.card-section', { has: page.locator('h3', { hasText: /^Limits$/ }) })
    const decline = card.getByRole('switch').filter({ hasText: 'Decline unanswered approvals' })
    await decline.scrollIntoViewIfNeeded()
    await expect(decline).toContainText('An approval card nobody answers in this long is declined')
    await expect(decline).toHaveAttribute('aria-checked', 'false')
    const after = card.locator('.value-row', { hasText: /^After/ })
    await expect(after).toHaveCount(0)
    await card.screenshot({ path: 'test-results/approval-wait-off.png' })

    await decline.click()
    await expect(decline).toHaveAttribute('aria-checked', 'true')
    await expect(after.locator('.stepper-value')).toHaveText('30 min')
    await expect.poll(async () => (await limits(page, botId!))?.approvalWait).toEqual({ on: true, at: 30 })
    await card.screenshot({ path: 'test-results/approval-wait-on.png' })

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
      await card.screenshot({ path: `test-results/approval-wait-5min-${scheme}.png` })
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
