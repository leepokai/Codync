import { test, expect, type Page } from '@playwright/test'
import { MOVE_TO_APPLICATIONS, NOT_INSTALLED } from '../src/shared/update-failure.ts'
import { showUpdate } from './app-model.ts'
import { animationsDone, attach, shoot, withPrefs } from './sandbox.ts'

const release = { supported: true, availableVersion: '99.0.0' }

/** Runs `check` in the app's own window, in English. */
async function inWindow(check: (page: Page) => Promise<void>) {
  const { browser, page } = await attach()
  const restore = await withPrefs(page, { appLanguage: 'en' })
  try {
    await check(page)
  } finally {
    await restore()
    // Takes back what the test told the window.
    await page.reload().catch(() => {})
    await browser.close()
  }
}

test('an update that did not install says what to do each time, and offers a retry where one can help', async () => {
  await inWindow(async (page) => {
    const version = await page.evaluate(() => window.codync.appVersion)
    const dialog = page.getByRole('alertdialog', { name: `Codync is still on version ${version}` })
    for (const [where, error, says, answers] of [
      ['in-place', NOT_INSTALLED, "The update didn't install. Try again, or download Codync again from codync.dev.", ['Not now', 'Try again']],
      ['moved', MOVE_TO_APPLICATIONS, 'Move it to the Applications folder, open it there and update again.', ['OK']],
    ] as const) {
      for (const answer of answers) {
        await showUpdate(page, { ...release, error, notInstalled: true })
        await expect(dialog).toContainText(says)
        await expect(dialog.getByRole('button')).toHaveText([...answers])
        await animationsDone(dialog)
        await shoot(dialog, test.info().outputPath(`${where}.png`))
        await dialog.getByRole('button', { name: answer }).click()
        await expect(dialog).toHaveCount(0)
        // The next try.
        await showUpdate(page, { error: null, notInstalled: false })
      }
    }
  })
})

test('the Update badge says on hover that an update did not install, and leaves what the system said to Settings', async () => {
  await inWindow(async (page) => {
    const badge = page.locator('.nav-rail .update-badge')
    for (const [error, tooltip] of [
      [null, 'Update to 99.0.0'],
      [NOT_INSTALLED, NOT_INSTALLED],
      [MOVE_TO_APPLICATIONS, MOVE_TO_APPLICATIONS],
      ['net::ERR_INTERNET_DISCONNECTED', 'Update to 99.0.0'],
    ] as const) {
      await showUpdate(page, { ...release, error, notInstalled: false })
      await expect(badge).toHaveAttribute('title', tooltip)
      await expect(page.getByRole('alertdialog', { name: 'Codync is still on version' }), 'nobody chose this update').toHaveCount(0)
      await expect(badge, 'what a press does').toHaveAccessibleName('Update to 99.0.0')
    }
  })
})
