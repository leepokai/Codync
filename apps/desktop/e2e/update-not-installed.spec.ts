import { test, expect, type Page } from '@playwright/test'
import { showUpdate } from './app-model.ts'
import { animationsDone, attach, openPage, shoot, valueRow, withPrefs } from './sandbox.ts'

const release = { supported: true, availableVersion: '99.0.0' }
const NOT_INSTALLED = "The update didn't install. Try again, or download Codync again from codync.dev. Your bots and chats stay."
const MUST_MOVE = "Codync can't update itself where it is now. Move it to the Applications folder, open it there and update again."
/** What can have gone wrong with an update nobody chose, and what each place says of it. */
const problems = [
  { error: null, tooltip: 'Update to 99.0.0', settings: null },
  { error: { kind: 'notInstalled', chosen: false }, tooltip: NOT_INSTALLED, settings: NOT_INSTALLED },
  { error: { kind: 'mustMove', chosen: false }, tooltip: MUST_MOVE, settings: MUST_MOVE },
  { error: { kind: 'failed', message: 'net::ERR_INTERNET_DISCONNECTED' }, tooltip: 'Update to 99.0.0', settings: 'net::ERR_INTERNET_DISCONNECTED' },
] as const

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
    for (const [kind, says, answers] of [
      ['notInstalled', NOT_INSTALLED, ['Not now', 'Try again']],
      ['mustMove', MUST_MOVE, ['OK']],
    ] as const) {
      for (const answer of answers) {
        await showUpdate(page, { ...release, error: { kind, chosen: true } })
        await expect(dialog).toContainText(says)
        await expect(dialog.getByRole('button')).toHaveText([...answers])
        await animationsDone(dialog)
        await shoot(dialog, test.info().outputPath(`${kind}.png`))
        await dialog.getByRole('button', { name: answer }).click()
        await expect(dialog).toHaveCount(0)
        // The next try.
        await showUpdate(page, { error: null })
      }
    }
  })
})

test('the dialog of an update that did not install keeps its answer while it closes for the next try', async () => {
  await inWindow(async (page) => {
    const dialog = page.getByRole('alertdialog', { name: 'Codync is still on version' })
    await showUpdate(page, { ...release, error: { kind: 'mustMove', chosen: true } })
    await expect(dialog).toBeVisible()
    const answers = await dialog.evaluateHandle((card) => {
      const seen = new Set<string>()
      const look = () => { for (const button of card.querySelectorAll('button')) seen.add(button.textContent) }
      look()
      new MutationObserver(look).observe(card, { subtree: true, childList: true, characterData: true })
      return seen
    })
    // The menu bar's Retry starts one with the dialog still open.
    await showUpdate(page, { error: null })
    await expect(dialog).toHaveCount(0)
    expect(await answers.evaluate((seen) => [...seen])).toEqual(['OK'])
  })
})

test('the Update badge says on hover that an update did not install, and leaves what the system said to Settings', async () => {
  await inWindow(async (page) => {
    const badge = page.locator('.nav-rail .update-badge')
    for (const { error, tooltip } of problems) {
      await showUpdate(page, { ...release, error })
      await expect(badge).toHaveAttribute('title', tooltip)
      await expect(page.getByRole('alertdialog', { name: 'Codync is still on version' }), 'nobody chose this update').toHaveCount(0)
      await expect(badge, 'what a press does').toHaveAccessibleName('Update to 99.0.0')
    }
  })
})

test('Settings says what went wrong with an update, with a Retry', async () => {
  await inWindow(async (page) => {
    await openPage(page, 'Settings')
    await page.locator('.settings-item', { hasText: 'Updates' }).click()
    await expect(valueRow(page, 'Version')).toBeVisible()
    const row = page.locator('.settings-row').filter({ has: page.getByRole('button', { name: 'Retry', exact: true }) })
    for (const { error, settings } of problems) {
      await showUpdate(page, { ...release, error })
      await expect(row).toHaveText(settings === null ? [] : [`${settings}Retry`])
    }
  })
})
