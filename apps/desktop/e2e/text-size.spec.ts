import { test, expect, type Page } from '@playwright/test'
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

test('text size steps live, persists, and stays bounded without horizontal overflow', async () => {
  const { browser, page } = await attach()
  const restore = await withPrefs(page, { conversationFontSize: 12 })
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

    await setPref(page, 'conversationFontSize', 11)
    await expect(value).toHaveText('11 pt')
    await expect(row.getByRole('button', { name: 'Decrease', exact: true })).toBeDisabled()
    await expect.poll(() => fitsWidth(page)).toBe(true)
    await openPage(page, 'Bots')
    await expect.poll(() => fitsWidth(page)).toBe(true)

    await openGeneralSettings(page)
    await setPref(page, 'conversationFontSize', 18)
    await expect(value).toHaveText('18 pt')
    await expect(row.getByRole('button', { name: 'Increase', exact: true })).toBeDisabled()
    await expect.poll(() => fitsWidth(page)).toBe(true)
    await openPage(page, 'Bots')
    await expect.poll(() => fitsWidth(page)).toBe(true)
  } finally {
    await restore()
    await browser.close()
  }
})
