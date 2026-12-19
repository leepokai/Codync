import { test, expect, type Page } from '@playwright/test'
import { attach, openGeneralSettings, valueRow } from './sandbox.ts'

type Bridge = { codync: { notifications: { supported: boolean; level(): Promise<string>; setLevel(level: string): Promise<string> } } }

/** The main process's saved setting, through the bridge the Settings switch uses. */
const saved = (page: Page) => page.evaluate(() => (window as unknown as Bridge).codync.notifications.level())
const save = (page: Page, level: string) => page.evaluate((level) => (window as unknown as Bridge).codync.notifications.setLevel(level), level)

// Which alerts reach the main process is BotSync's (src/renderer/store/bot-sync.test.ts); the main process's
// bridge can't be spied on from the window, so a notification on screen is checked by hand.
/** The Notifications picker while it shows `level`: the voice input shortcut's picker (macOS) can show "Off" too. */
const picker = (page: Page, level: string) => valueRow(page, 'Notifications').locator(`.choice-picker[title="${level}"]`)

/** Each option says what it does under its name, so it is matched by how it starts. */
async function choose(page: Page, from: string, to: string) {
  await picker(page, from).click()
  await page.getByRole('menuitemradio', { name: new RegExp(`^${to}`) }).click()
  await expect(picker(page, to)).toBeVisible()
}

test('system notifications start off and the level keeps what was picked', async () => {
  const { browser, page } = await attach()
  try {
    test.skip(!(await page.evaluate(() => (window as unknown as Bridge).codync.notifications.supported)), 'This system shows no notifications.')
    await save(page, 'off') // A sandbox used before may have it on: off is what a new install has.

    await openGeneralSettings(page)
    await expect(picker(page, 'Off')).toBeVisible()
    await choose(page, 'Off', 'Only when needed')
    expect(await saved(page)).toBe('needed')

    await page.reload()
    await openGeneralSettings(page)
    await choose(page, 'Only when needed', 'Important')
    expect(await saved(page)).toBe('important')
  } finally {
    await save(page, 'off').catch(() => {})
    await page.reload() // Closes Settings, which would cover the next spec.
    await browser.close()
  }
})
