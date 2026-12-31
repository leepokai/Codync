import { test, expect, type Locator, type Page } from '@playwright/test'
import { standIn } from './app-model.ts'
import { appPage, attach, openPage, shoot } from './sandbox.ts'

/** The symbol drawn: its mask on macOS, its fallback drawing elsewhere. */
const shape = (l: Locator) => l.evaluate((e) => (e as HTMLElement).style.maskImage || e.innerHTML)
const iconOn = (button: Locator) => button.locator('svg, span[aria-hidden]').first()
/** The page's heading, in its order: the icon, the title and the computer capsule. */
const heading = (page: Page) => [0, 1, 2].map((at) => appPage(page).locator('.market-heading > :first-child > *').nth(at))

// The Marketplace title wears the rail's own icon, and the computer capsule still sits beside it.
test('the Marketplace title leads with its rail icon, the computer capsule beside it', async () => {
  const { browser, page } = await attach()
  try {
    await openPage(page, 'Marketplace')
    const [icon, title, capsule] = heading(page)
    await expect(title).toHaveText('Marketplace')
    const rail = page.locator('.nav-rail').getByRole('button', { name: 'Marketplace', exact: true })
    const drawn = await shape(icon)
    expect(drawn).not.toBe('')
    expect(drawn).toBe(await shape(iconOn(rail)))
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      const [i, t, c] = await Promise.all([icon, title, capsule].map(async (l) => (await l.boundingBox())!))
      expect(i.x + i.width).toBeLessThanOrEqual(t.x + 1)
      expect(t.x + t.width).toBeLessThanOrEqual(c.x + 1)
      for (const b of [i, c]) expect(Math.abs(b.y + b.height / 2 - (t.y + t.height / 2))).toBeLessThan(4)
      await expect(capsule).toHaveClass(/choice-picker|market-computer/)
      if (process.env.SHOT_DIR) await shoot(appPage(page).locator('.market-heading'), `${process.env.SHOT_DIR}/marketplace-heading-${scheme}.png`)
    }
  } finally {
    await page.emulateMedia({ colorScheme: null })
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})

// Headings show with several computers; each has a button to its own Marketplace.
test("a computer's heading in the bot list opens that computer's Marketplace, by the page's own icon", async () => {
  const { browser, page } = await attach()
  try {
    await standIn(page, true)
    const open = page.getByRole('region', { name: 'Other Mac', exact: true }).getByRole('button', { name: 'Marketplace', exact: true })
    const drawn = await shape(iconOn(open))
    expect(drawn).not.toBe('')
    await open.click()
    const [icon, title, capsule] = heading(page)
    await expect(title).toHaveText('Marketplace')
    await expect(capsule).toContainText('Other Mac')
    expect(await shape(icon)).toBe(drawn)
  } finally {
    await standIn(page, false).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})
