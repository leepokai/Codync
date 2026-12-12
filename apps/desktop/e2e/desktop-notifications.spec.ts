import { test, expect, type Page } from '@playwright/test'
import { attach, openGeneralSettings } from './sandbox.ts'

type Bridge = { codync: { notifications: { supported: boolean; level(): Promise<string>; setLevel(level: string): Promise<string> } } }

/** The main process's saved setting, through the bridge the Settings switch uses. */
const saved = (page: Page) => page.evaluate(() => (window as unknown as Bridge).codync.notifications.level())
const save = (page: Page, level: string) => page.evaluate((level) => (window as unknown as Bridge).codync.notifications.setLevel(level), level)

// Which alerts reach the main process is BotSync's (src/renderer/store/bot-sync.test.ts); the main process's
// bridge can't be spied on from the window, so a notification on screen is checked by hand.
test('system notifications start off and the level keeps what was picked', async () => {
  const { browser, page } = await attach()
  const picker = page.locator('.value-row').filter({ hasText: 'Notifications' }).getByRole('button')
  const pick = async (label: string) => {
    await picker.click()
    await page.getByRole('menuitem').filter({ hasText: label }).click()
  }
  try {
    test.skip(!(await page.evaluate(() => (window as unknown as Bridge).codync.notifications.supported)), 'This system shows no notifications.')
    await save(page, 'off') // A sandbox used before may have it on: off is what a new install has.

    await openGeneralSettings(page)
    await expect(picker).toHaveText('Off')
    await pick('Only when needed')
    await expect(picker).toHaveText('Only when needed')
    expect(await saved(page)).toBe('needed')

    await page.reload()
    await openGeneralSettings(page)
    await expect(picker).toHaveText('Only when needed')
    await pick('Important')
    expect(await saved(page)).toBe('important')
  } finally {
    await save(page, 'off').catch(() => {})
    await page.reload() // Closes Settings, which would cover the next spec.
    await browser.close()
  }
})
