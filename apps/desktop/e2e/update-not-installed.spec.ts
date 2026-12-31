import { test, expect } from '@playwright/test'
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
