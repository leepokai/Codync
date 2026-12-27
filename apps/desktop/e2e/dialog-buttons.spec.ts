import { test, expect, type Locator, type Page } from '@playwright/test'
import { join } from 'node:path'
import { animationsDone, api, attach, echoBot, frames, rosterRow, shoot } from './sandbox.ts'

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
      // The buttons' fill fades between schemes (`--hover`): a frame for the transition to start, then its end.
      await frames(page, 2)
      await animationsDone(dialog)
      await shoot(dialog, join(dir, `${shot}-${scheme}.png`))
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

test('Deleting a group chat says so, from the list and from its editor', async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const name = `Dialog room e2e ${stamp}`
  const made: string[] = []
  const asked = async (shot: string) => {
    const dialog = page.getByRole('alertdialog').filter({ hasText: `Delete ${name}?` })
    await expect(dialog).toContainText('Its bots and their own chats stay.')
    await checkRow(page, dialog, 'Delete group chat', shot)
  }
  try {
    made.push((await echoBot(page, `Dialog member e2e ${stamp}`)).id)
    made.push((await api<{ bot: { id: string } }>(page, 'createBot', { name, kind: 'group', members: [...made] })).bot.id)
    await rosterRow(page, name).click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Delete', exact: true }).click()
    await asked('delete-group')
    await rosterRow(page, name).click()
    const members = page.locator('.details-members')
    if (!(await members.isVisible())) await page.locator('.title-pill').click()
    await members.getByRole('button', { name: 'Add Member', exact: true }).click()
    await page.getByRole('button', { name: 'Delete group chat', exact: true }).click()
    await asked('delete-group-editor')
  } finally {
    for (const botId of made.reverse()) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("A dialog's text and fields keep it 340 wide; the workflow Script dialog keeps its own width", async () => {
  const { browser, page } = await attach()
  type Listed = { workflows: { id: string }[] }
  const ids = async () => (await api<Listed>(page, 'workflows', {})).workflows.map((w) => w.id)
  const before = new Set(await ids())
  // The layout width: the card scales in from 0.98 (`.dialog-card` transform), which a bounding box would catch mid-way.
  const width = (locator: Locator) => locator.evaluate((el) => (el as HTMLElement).offsetWidth)
  try {
    await page.locator('.nav-rail [data-page="workflows"]').click()
    const list = page.locator('aside.sidebar')
    if ((await width(list)) < 50) await page.getByRole('button', { name: 'Toggle Sidebar', exact: true }).click()
    await page.locator('.sidebar-header').getByRole('button', { name: 'New workflow', exact: true }).click()

    await page.locator('.workflow-title[aria-haspopup="menu"]').click()
    await page.getByRole('menuitem', { name: 'Rename', exact: true }).click()
    const rename = page.getByRole('alertdialog', { name: 'Rename' })
    await rename.getByRole('textbox', { name: 'Name' }).fill('A workflow name long enough to wrap the card if it could widen it')
    // The alertdialog is the card itself.
    const card = rename
    expect(await width(card), 'the card stays at its narrowest').toBeCloseTo(340, 0)
    expect(await width(rename.getByRole('textbox', { name: 'Name' })), 'the field fills it').toBeCloseTo(340 - 40, 0)
    await rename.getByRole('button', { name: 'Cancel', exact: true }).click()
    await expect(rename).toHaveCount(0)

    await page.getByRole('button', { name: 'Script', exact: true }).click()
    const script = page.getByRole('alertdialog', { name: 'Script' })
    expect(await width(script), 'wider than a confirm').toBeGreaterThan(440)
    await script.getByRole('button', { name: 'Cancel', exact: true }).click()
    await expect(script).toHaveCount(0)
  } finally {
    for (const id of await ids().catch(() => [])) if (!before.has(id)) await api(page, 'deleteWorkflow', { id }).catch(() => {})
    await browser.close()
  }
})
