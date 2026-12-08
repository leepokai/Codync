import { test, expect, type Locator, type Page } from '@playwright/test'
import { chatWindowMinWidth } from '../src/shared/chat-layout.ts'
import { attach, openGeneralSettings, openPage, setPref, useEnglish, withPrefs } from './sandbox.ts'

useEnglish()

/** The live text-size variables and two representative computed sizes. */
const sizes = (page: Page) => page.evaluate(() => {
  const root = getComputedStyle(document.documentElement)
  const item = document.querySelector('.settings-item')
  return {
    scale: Number(root.getPropertyValue('--scale')),
    conversation: root.getPropertyValue('--conversation').trim(),
    body: parseFloat(getComputedStyle(document.body).fontSize),
    item: item ? parseFloat(getComputedStyle(item).fontSize) : 0,
  }
})

const fitsWidth = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)

/** The stepper's buttons and value are inside the visible row, not merely inside the document. */
const expectStepperVisible = async (page: Page, row: Locator) => {
  await row.scrollIntoViewIfNeeded()
  const rowBox = await row.boundingBox()
  expect(rowBox).not.toBeNull()
  if (!rowBox) return
  const windowWidth = await page.evaluate(() => innerWidth)
  for (const part of [
    row.getByRole('button', { name: 'Decrease', exact: true }),
    row.locator('.stepper-value'),
    row.getByRole('button', { name: 'Increase', exact: true }),
  ]) {
    const box = await part.boundingBox()
    expect(box).not.toBeNull()
    if (!box) continue
    expect(box.x).toBeGreaterThanOrEqual(rowBox.x - 1)
    expect(box.x + box.width).toBeLessThanOrEqual(rowBox.x + rowBox.width + 1)
    expect(box.x + box.width).toBeLessThanOrEqual(windowWidth + 1)
    await expect(part).toBeVisible()
    expect(await part.evaluate((element) => {
      const rect = element.getBoundingClientRect()
      const hit = document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2)
      return hit === element || element.contains(hit)
    })).toBe(true)
  }
}

test('text size steps live, persists, and stays bounded without horizontal overflow', async () => {
  const { browser, page } = await attach()
  const restore = await withPrefs(page, { conversationFontSize: 12 })
  const [width, height] = await page.evaluate(() => [outerWidth, outerHeight])
  try {
    await openGeneralSettings(page)
    const row = page.locator('.value-row').filter({ hasText: 'Text size' })
    const value = row.locator('.stepper-value')
    await expect(value).toHaveText('12 pt (Default)')
    const before = await sizes(page)

    await row.getByRole('button', { name: 'Increase', exact: true }).click()
    await expect(value).toHaveText('13 pt')
    expect(await page.evaluate(() => localStorage.getItem('conversationFontSize'))).toBe('13')
    const larger = await sizes(page)
    expect(larger.scale).toBeCloseTo(13 / 12)
    expect(larger.conversation).toBe('13px')
    expect(larger.body).toBeGreaterThan(before.body)
    expect(larger.item).toBeGreaterThan(before.item)

    await page.reload()
    await expect(page.locator('.nav-rail')).toBeVisible({ timeout: 30_000 })
    await openGeneralSettings(page)
    await expect(value).toHaveText('13 pt')

    await row.getByRole('button', { name: 'Decrease', exact: true }).click()
    await expect(value).toHaveText('12 pt (Default)')
    const reset = await sizes(page)
    expect(reset.scale).toBe(1)
    expect(reset.conversation).toBe('12px')

    // The narrowest window is where a wide value could push the stepper out of its row.
    await page.evaluate(() => resizeTo(300, 200))
    // Windows keeps a little of that frame for its own chrome; the exact floor is window-minimum.spec.ts's check.
    await expect.poll(() => page.evaluate(() => innerWidth)).toBeLessThanOrEqual(chatWindowMinWidth)

    await setPref(page, 'conversationFontSize', 11)
    await expect(value).toHaveText('11 pt')
    await expect(row.getByRole('button', { name: 'Decrease', exact: true })).toBeDisabled()
    await expect.poll(() => fitsWidth(page)).toBe(true)
    await expectStepperVisible(page, row)
    await openPage(page, 'Bots')
    await expect.poll(() => fitsWidth(page)).toBe(true)

    await openGeneralSettings(page)
    await setPref(page, 'conversationFontSize', 18)
    await expect(value).toHaveText('18 pt')
    await expect(row.getByRole('button', { name: 'Increase', exact: true })).toBeDisabled()
    await expect.poll(() => fitsWidth(page)).toBe(true)
    await expectStepperVisible(page, row)
    await openPage(page, 'Bots')
    await expect.poll(() => fitsWidth(page)).toBe(true)
  } finally {
    await page.evaluate(([w, h]) => resizeTo(w, h), [width, height]).catch(() => {})
    await restore()
    await browser.close()
  }
})
