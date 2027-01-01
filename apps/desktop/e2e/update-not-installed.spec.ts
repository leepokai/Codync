import { test, expect } from '@playwright/test'
import { MOVE_TO_APPLICATIONS, NOT_INSTALLED } from '../src/shared/update-failure.ts'
import { showOnRail } from './app-model.ts'
import { animationsDone, attach, e2eModule, shoot, withPrefs } from './sandbox.ts'

// The window loads it from the dev server, which serves files under apps/ by path.
const fixture = e2eModule('update-not-installed-fixture.tsx')

test('an update that did not install says what to do, and offers a retry where one can help', async () => {
  const { browser, page } = await attach()
  const restore = await withPrefs(page, { appLanguage: 'en' })
  const close = () => page.evaluate(() => (window as unknown as { unmountNotice?: () => void }).unmountNotice?.())
  try {
    const version = await page.evaluate(() => window.codync.appVersion)
    const dialog = page.getByRole('alertdialog', { name: `Codync is still on version ${version}` })
    for (const [where, says, answers] of [
      ['in place', "The update didn't install. Try again, or download Codync again from codync.dev.", ['Not now', 'Try again']],
      ['moved', 'Move it to the Applications folder, open it there and update again.', ['OK']],
    ] as const) {
      for (const answer of answers) {
        await page.evaluate(async ({ path, where }) => {
          const { mount } = await import(path) as typeof import('./update-not-installed-fixture.tsx')
          ;(window as unknown as { unmountNotice: () => void }).unmountNotice = mount(where)
        }, { path: fixture, where })
        await expect(dialog).toContainText(says)
        await expect(dialog.getByRole('button')).toHaveText([...answers])
        await animationsDone(dialog)
        await shoot(dialog, test.info().outputPath(`${where.replace(' ', '-')}.png`))
        await dialog.getByRole('button', { name: answer }).click()
        await expect(dialog).toHaveCount(0)
        await close()
      }
    }
  } finally {
    await close()
    await restore()
    await browser.close()
  }
})

test('the Update badge says on hover that an update did not install, and leaves what the system said to Settings', async () => {
  const { browser, page } = await attach()
  const restore = await withPrefs(page, { appLanguage: 'en' })
  const badge = page.locator('.nav-rail .update-badge')
  try {
    for (const [updateError, tooltip] of [
      [null, 'Update to 99.0.0'],
      [NOT_INSTALLED, NOT_INSTALLED],
      [MOVE_TO_APPLICATIONS, MOVE_TO_APPLICATIONS],
      ['net::ERR_INTERNET_DISCONNECTED', 'Update to 99.0.0'],
    ] as const) {
      await showOnRail(page, { update: true, updateError })
      await expect(badge).toHaveAttribute('title', tooltip)
      await expect(badge, 'what a press does').toHaveAccessibleName('Update to 99.0.0')
    }
  } finally {
    await restore()
    // Takes the badge off the rail.
    await page.reload().catch(() => {})
    await browser.close()
  }
})
