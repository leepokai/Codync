import { test, expect } from '@playwright/test'
import { attach, openGeneralSettings, useEnglish } from './sandbox.ts'

useEnglish()

// The switch shows what the main process answers: whether the icon is really there, not what was asked for.
test('the menu bar icon can be hidden and shown again, and the choice stays', async () => {
  const { browser, page } = await attach()
  try {
    test.skip(await page.evaluate(() => window.codync.platform !== 'darwin'), 'only macOS has a menu bar icon to hide')
    const shown = () => page.evaluate(() => window.codync.app.showInMenuBar())
    const row = page.getByRole('switch', { name: 'Show in menu bar' })
    await openGeneralSettings(page)
    await expect(row).toHaveAttribute('aria-checked', 'true')
    expect(await shown()).toBe(true)

    await row.click()
    await expect(row).toHaveAttribute('aria-checked', 'false')
    expect(await shown()).toBe(false)

    await page.reload()
    await openGeneralSettings(page)
    await expect(row).toHaveAttribute('aria-checked', 'false')

    await row.click()
    await expect(row).toHaveAttribute('aria-checked', 'true')
    expect(await shown()).toBe(true)
  } finally {
    await page.evaluate(() => window.codync.app.setShowInMenuBar(true))
    await browser.close()
  }
})
