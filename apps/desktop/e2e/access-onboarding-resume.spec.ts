import { test, expect } from '@playwright/test'
import { attach, withPrefs } from './sandbox.ts'

// macOS quits and reopens the app for a permission (Quit & Reopen): setup picks up where it was, not on its first page.
test('computer access setup picks up after the app reopens, and forgets the page once finished', async () => {
  const { browser, page } = await attach()
  const restore = await withPrefs(page, { computerAccessSetup: null, accessOnboardingPage: null })
  try {
    test.skip(await page.evaluate(() => window.codync.platform !== 'darwin'), 'The macOS setup pages.')
    await page.reload()
    const setup = page.getByRole('region', { name: 'Computer access setup' })
    await expect(setup.getByText('1 / 4')).toBeVisible()
    await setup.getByRole('button', { name: /^(Continue|Set up later)/ }).click()
    await expect(setup.getByText('2 / 4')).toBeVisible()
    expect(await page.evaluate(() => localStorage.getItem('accessOnboardingPage'))).toBe('"capture"')
    await page.reload()
    // Screen recording, or a later page once it is granted: never Codync Screen (1 / 4) again.
    await expect(setup.getByText(/^[234] \/ 4$/)).toBeVisible()
    await setup.getByRole('radio', { name: 'GitHub Star' }).or(setup.getByRole('button', { name: 'GitHub Star' })).first().click()
    await setup.getByRole('button', { name: /Get started/ }).click()
    await expect(setup).toHaveCount(0)
    expect(await page.evaluate(() => localStorage.getItem('accessOnboardingPage'))).toBe('null')
  } finally {
    await restore()
    await browser.close()
  }
})
