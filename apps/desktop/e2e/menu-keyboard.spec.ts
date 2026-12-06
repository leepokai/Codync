import { test, expect, type Locator, type Page } from '@playwright/test'
import { api, attach, echoBot } from './sandbox.ts'

// The shared menus run on Base UI (components/Menu.tsx): they take the focus when they open, move with the arrow keys,
// open a submenu beside its row, filter by a search field, and hand the focus back when they close, unless a dialog
// a row opened has taken it.

const focusInside = (locator: Locator) => locator.evaluate((el) => el.contains(document.activeElement))
// Base UI focuses the menu's popup (`.anchored-panel`, role presentation), which holds the `role="menu"` list.
const menuHasFocus = (menu: Locator) => menu.evaluate((el) => (el.closest('.anchored-panel') ?? el).contains(document.activeElement))
const openMenu = (page: Page) => page.locator('[role="menu"]:not([data-ending-style])')

test('A dialog a menu row opens keeps the focus once the menu is gone', async () => {
  const { browser, page } = await attach()
  const name = `Menu focus e2e ${Date.now()}`
  let botId: string | undefined
  try {
    ;({ id: botId } = await echoBot(page, name))
    const row = page.locator('.roster-row', { hasText: name })
    await row.click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Delete', exact: true }).click()
    const dialog = page.getByRole('alertdialog').filter({ hasText: `Delete ${name}?` })
    await expect(dialog).toBeVisible()
    await expect(page.locator('[role="menu"]'), 'the menu has faded out').toHaveCount(0)
    await expect.poll(() => focusInside(dialog), 'the focus stayed in the dialog').toBe(true)
    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)
    await expect(row, 'Escape deleted nothing').toBeVisible()

    // The right-click menu's submenu opens beside it from the keyboard and closes again with ←.
    await row.click({ button: 'right' })
    const menu = openMenu(page)
    await expect.poll(() => menuHasFocus(menu.first()), 'the menu took the focus').toBe(true)
    const move = page.getByRole('menuitem', { name: 'Move to section', exact: true })
    await move.focus()
    await page.keyboard.press('ArrowRight')
    await expect(openMenu(page), 'the submenu opened beside').toHaveCount(2)
    // ← closes the submenu once it has the focus, as a person sees it does; pressed while the focus is still on the
    // row (the submenu takes it a frame after opening, later under load), ← reaches the menu instead and does nothing.
    await expect.poll(() => menuHasFocus(page.getByRole('menu', { name: 'Move to section', exact: true })), 'the submenu took the focus').toBe(true)
    await page.keyboard.press('ArrowLeft')
    await expect(openMenu(page), '← closed the submenu').toHaveCount(1)
    await page.keyboard.press('Escape')
    await expect(page.locator('[role="menu"]')).toHaveCount(0)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('A dropdown menu moves with the keyboard, and the add-node search filters and picks', async () => {
  const { browser, page } = await attach()
  type Listed = { workflows: { id: string }[] }
  const ids = async () => (await api<Listed>(page, 'workflows', {})).workflows.map((w) => w.id)
  const before = new Set(await ids())
  try {
    await page.locator('.nav-rail [data-page="workflows"]').click()
    const list = page.locator('aside.sidebar')
    if ((await list.evaluate((el) => (el as HTMLElement).offsetWidth)) < 50) await page.getByRole('button', { name: 'Toggle Sidebar', exact: true }).click()
    await page.locator('.sidebar-header').getByRole('button', { name: 'New workflow', exact: true }).click()

    // The title menu takes the focus; Escape hands it back to the title.
    const title = page.locator('.workflow-title[aria-haspopup="menu"]')
    await title.click()
    await expect.poll(() => menuHasFocus(openMenu(page)), 'the menu took the focus').toBe(true)
    await page.keyboard.press('ArrowDown')
    await expect(openMenu(page).locator('[data-highlighted]'), '↓ highlights a row').toHaveCount(1)
    await page.keyboard.press('Escape')
    await expect(page.locator('[role="menu"]')).toHaveCount(0)
    await expect(title, 'the focus went back to the title').toBeFocused()

    // The add-node menu's search field has the focus, filters the rows (by the English name too) and Return picks.
    const nodes = page.locator('.workflow-node')
    const count = await nodes.count()
    await page.locator('.workflow-add').click()
    const search = page.getByRole('searchbox', { name: 'Search nodes' })
    await expect(search).toBeFocused()
    await page.keyboard.type('approval')
    await expect(openMenu(page).getByRole('menuitem')).toHaveCount(1)
    await page.keyboard.press('Enter')
    await expect(page.locator('[role="menu"]')).toHaveCount(0)
    await expect(nodes).toHaveCount(count + 1)
  } finally {
    for (const id of await ids().catch(() => [])) if (!before.has(id)) await api(page, 'deleteWorkflow', { id }).catch(() => {})
    await browser.close()
  }
})
