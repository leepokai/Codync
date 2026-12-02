import { test, expect, type Locator, type Page } from '@playwright/test'
import { join } from 'node:path'
import { api, attach, echoBot } from './sandbox.ts'

// A confirmation dialog's answers sit in one row, Cancel first, each on its own fill and the same height
// (docs/design/ui-conventions.md): a long answer ("Delete bot and its conversation") widens the card instead of
// stacking under Cancel. `DIALOG_SHOTS=<dir>` also saves each dialog, light and dark.
async function checkRow(page: Page, dialog: Locator, answer: string, shot: string) {
  await expect(dialog).toBeVisible()
  const cancel = dialog.getByRole('button', { name: 'Cancel', exact: true })
  const action = dialog.getByRole('button', { name: answer, exact: true })
  const [c, a] = [await cancel.boundingBox(), await action.boundingBox()]
  if (!c || !a) throw new Error('The dialog has no buttons.')
  expect(Math.abs(c.y - a.y), 'one row').toBeLessThan(1)
  expect(Math.abs(c.height - a.height), 'same height').toBeLessThan(1)
  expect(c.x + c.width, 'Cancel first').toBeLessThanOrEqual(a.x)
  const fill = await cancel.evaluate((el) => getComputedStyle(el).backgroundColor)
  expect(fill, 'Cancel has a fill of its own').not.toBe('rgba(0, 0, 0, 0)')
  expect(await action.evaluate((el) => el.scrollWidth <= el.clientWidth), 'the answer is not cut').toBe(true)
  const dir = process.env.DIALOG_SHOTS
  if (dir) {
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      await page.waitForTimeout(200)
      await dialog.locator('.dialog-card').screenshot({ path: join(dir, `${shot}-${scheme}.png`) })
    }
    await page.emulateMedia({ colorScheme: null })
  }
  await cancel.click()
  await expect(dialog).toHaveCount(0)
}

test("A confirmation dialog's answers share one row, Cancel first, each filled", async () => {
  const { browser, page } = await attach()
  const name = `Dialog e2e ${Date.now()}`
  let botId: string | undefined
  try {
    ;({ id: botId } = await echoBot(page, name))
    const row = page.locator('.roster-row', { hasText: name })
    const open = async (item: string) => {
      await row.click({ button: 'right' })
      await page.getByRole('menuitem', { name: item, exact: true }).click()
    }
    await open('Delete')
    await checkRow(page, page.getByRole('alertdialog').filter({ hasText: `Delete ${name}?` }), 'Delete bot and its conversation', 'delete-bot')
    await open('New session')
    await checkRow(page, page.getByRole('alertdialog').filter({ hasText: 'Start a new session?' }), 'New session', 'new-session')
    await expect(row, 'Cancel deleted nothing').toBeVisible()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
