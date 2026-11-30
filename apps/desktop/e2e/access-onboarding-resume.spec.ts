import { test, expect } from '@playwright/test'
import { attach, setPref } from './sandbox.ts'

// macOS quits and reopens the app for a permission (Quit & Reopen): setup picks up where it was, not on its first page.
test('computer access setup picks up after the app reopens, and forgets the page once finished', async () => {
  const { browser, page } = await attach()
  try {
    test.skip(await page.evaluate(() => window.codync.platform !== 'darwin'), 'The macOS setup pages.')
    await setPref(page, 'computerAccessSetup', null)
    await setPref(page, 'accessOnboardingPage', 'capture')
    await page.reload()
    const setup = page.getByRole('region', { name: 'Computer access setup' })
    // Screen recording, or a later page once it is granted: never Codync Screen (1 / 4) again.
    await expect(setup.getByText(/^[234] \/ 4$/)).toBeVisible()
    await setup.getByRole('radio', { name: 'GitHub Star' }).or(setup.getByRole('button', { name: 'GitHub Star' })).first().click()
    await setup.getByRole('button', { name: /Get started/ }).click()
    await expect(setup).toHaveCount(0)
    expect(await page.evaluate(() => localStorage.getItem('accessOnboardingPage'))).toBe('null')
  } finally {
    await setPref(page, 'computerAccessSetup', 'later')
    await browser.close()
  }
})
