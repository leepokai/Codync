import { test, expect, type Page } from '@playwright/test'
import { api, attach, workBot } from './sandbox.ts'

// Every loading state draws the app's own thinking orb (a halftone dot disc on a canvas), never a turning arc.

test("the Work capsule's working mark is the thinking orb, and no turning arc is left", async () => {
  const { browser, page } = await attach()
  const name = `Loading orb e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await workBot(page, name)).id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'ADD Wait for the build|HOLD:orb' })

    const capsule = page.locator('.work-capsule')
    await expect(capsule).toContainText('Work ·')
    await page.waitForTimeout(300)
    await capsule.screenshot({ path: test.info().outputPath('work-capsule.png') })
    await page.screenshot({ path: test.info().outputPath('chat.png') })
    const mark = capsule.locator('.spinner')
    await expect(mark).toHaveAttribute('aria-label', 'Loading')
    await expect(mark.locator('canvas')).toHaveCount(1)
    await expect(page.locator('svg.spinner')).toHaveCount(0)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

async function cleanUp(page: Page, botId: string | undefined) {
  if (!botId) return
  await api(page, 'stopWork', { botId }).catch(() => {})
  await api(page, 'deleteBot', { botId }).catch(() => {})
}
