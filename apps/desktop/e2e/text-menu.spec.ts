import { readdirSync } from 'node:fs'
import { join } from 'node:path'
import { test, expect, type Locator, type Page } from '@playwright/test'
import { api, attach, echoBot, frames, openDetails, openPage, rosterRow, sandbox, useEnglish } from './sandbox.ts'

// The right-click menu of a text field (views/TextMenu.tsx, issue #846): on a misspelled word its suggestions and Add to
// dictionary, then Cut, Copy, Paste and Select all. It acts on the field, and closes, as a system menu would.

useEnglish()

const menu = (page: Page) => page.locator('.text-menu:not([data-ending-style])')
const row = (page: Page, name: string) => menu(page).getByRole('menuitem', { name, exact: true })
const copy = (page: Page, text: string) => page.evaluate((text) => window.codync.app.copy(text), text)

/** A click held as a finger holds it: a menu closes as the button goes down, so the release finds what was under it. */
const press = (page: Page, x: number, y: number) => page.mouse.click(x, y, { delay: 100 })

/** Presses the window's left edge, beside any dialog or menu. */
const pressEdge = (page: Page) => press(page, 8, 400)

/** Waits until the menu has faded out: before that, a press lands on what it still covers. */
const closed = (page: Page) => expect(page.locator('.text-menu')).toHaveCount(0)

/** Right-clicks `field` on its first word. */
async function openMenu(field: Locator) {
  await field.click({ button: 'right', position: { x: 20, y: 12 } })
  await expect(menu(field.page())).toBeVisible()
}

async function choose(page: Page, name: string) {
  await row(page, name).click()
  await closed(page)
}

async function openAndChoose(field: Locator, name: string) {
  await openMenu(field)
  await choose(field.page(), name)
}

async function escape(page: Page) {
  await page.keyboard.press('Escape')
  await closed(page)
}

/**
 * Types `text` into `field` and opens the menu on its first word, a misspelled one. A right-click before the spelling
 * checker has marked the word finds nothing, and only typing has it checked again, so every try after the first types
 * the text anew.
 */
async function openOnMisspelled(field: Locator, text: string) {
  const page = field.page()
  const type = async () => {
    await field.fill('')
    await field.pressSequentially(text)
  }
  await type()
  await expect(async () => {
    await openMenu(field)
    const marked = await row(page, 'Add to dictionary').isVisible()
    if (!marked) {
      await escape(page)
      await type()
    }
    expect(marked, `“${text}” has a spelling mark`).toBe(true)
  }).toPass({ intervals: [250, 500, 1000, 2000], timeout: 40_000 })
}

/** Opens a new bot's chat, runs `body` with its message box, and deletes the bot. */
async function inChat(name: string, body: (at: { page: Page; botId: string; name: string; box: Locator }) => Promise<void>) {
  const { browser, page } = await attach()
  const title = `${name} e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, title)).id
    await rosterRow(page, title).click()
    await body({ page, botId, name: title, box: page.locator('.chat-view .composer-input') })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
}

test('the sandbox has the spelling dictionary this Electron asks for, so none is downloaded', () => {
  test.skip(process.platform !== 'linux', 'macOS and Windows check with the system\'s dictionary')
  const files = readdirSync(join(sandbox().home, 'desktop/Dictionaries')).filter((file) => file.startsWith('en-US'))
  expect(files, 'another version is wanted: e2e/spelling/README.md').toEqual(readdirSync(join(__dirname, 'spelling')).filter((file) => file.endsWith('.bdic')))
})

test('a spelling suggestion takes the word\'s place in the message box, and typing goes on after it', async () => {
  await inChat('Text menu suggestion', async ({ page, box }) => {
    await openOnMisspelled(box, 'recieve it ')
    await page.screenshot({ path: test.info().outputPath('text-menu.png') })
    await row(page, 'receive').click()
    await page.keyboard.type('d')
    await expect(box).toHaveAttribute('data-value', 'received it ')
    await page.keyboard.press('ControlOrMeta+z')
    await page.keyboard.press('ControlOrMeta+z')
    await expect(box, 'Undo took back the letter, then the suggestion').toHaveAttribute('data-value', 'recieve it ')
    await closed(page)

    // From the keyboard: Return picks the row, and neither sends the message nor breaks its line.
    await openOnMisspelled(box, 'recieve it ')
    await page.keyboard.press('ArrowDown')
    await expect(menu(page).locator('[data-highlighted]')).toHaveText('receive')
    await page.keyboard.press('Enter')
    await closed(page)
    await expect(box).toHaveAttribute('data-value', 'receive it ')
    await expect(page.locator('.transcript .bubble')).toHaveCount(0)

    await openMenu(box)
    await escape(page)
    await expect(box, 'Escape gives the message box the focus back').toBeFocused()
    await expect(box).toHaveAttribute('data-value', 'receive it ')
  })
})

test('Cut, Copy, Paste and Select all act on the field, and are dimmed with nothing to act on', async () => {
  await inChat('Text menu edit', async ({ page, box }) => {
    await copy(page, 'pasted')
    await openMenu(box)
    for (const name of ['Cut', 'Copy', 'Select all']) await expect(row(page, name)).toBeDisabled()
    await choose(page, 'Paste')
    await expect(box).toHaveAttribute('data-value', 'pasted')

    await openAndChoose(box, 'Select all')
    await page.keyboard.type('draft')
    await expect(box).toHaveAttribute('data-value', 'draft')

    // Over the selection, which the right-click keeps.
    await openAndChoose(box, 'Select all')
    await openAndChoose(box, 'Copy')
    await openAndChoose(box, 'Paste')
    await expect(box, 'Copy put the draft on the clipboard').toHaveAttribute('data-value', 'draft')
    await openAndChoose(box, 'Select all')
    await openAndChoose(box, 'Cut')
    await expect(box).toHaveAttribute('data-value', '')
  })
})

test('a number that is saved once the focus leaves its field stays as typed while the menu is open', async () => {
  await inChat('Text menu number', async ({ page, botId }) => {
    const saved = async () => (await api<{ bot: { maxThreads: number | null } }>(page, 'updateBot', { id: botId })).bot.maxThreads
    await api(page, 'updateBot', { id: botId, maxThreads: 4 })
    const field = (await openDetails(page, 'Settings')).getByRole('textbox', { name: 'At most' })
    await expect(field).toHaveValue('4')
    await copy(page, '7')
    await field.fill('')
    // Losing the focus with no number to save would bring back the old one.
    await openMenu(field)
    await expect(field).toHaveValue('')
    await pressEdge(page)
    await closed(page)
    await expect(field, 'the press that closed the menu took no focus either').toHaveValue('')
    await openAndChoose(field, 'Paste')
    await expect(field).toHaveValue('7')
    expect(await saved()).toBe(4)
    await page.keyboard.press('Enter')
    await expect.poll(saved).toBe(7)
  })
})

test('closing the menu over a dialog leaves the dialog open with what was typed', async () => {
  await inChat('Text menu dialog', async ({ page, name }) => {
    await rosterRow(page, name).click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Move to section', exact: true }).hover()
    await page.getByRole('menuitem', { name: 'New section…', exact: true }).click()
    const field = page.getByRole('alertdialog').getByRole('textbox')
    await field.fill('Half a name')

    await openMenu(field)
    await pressEdge(page)
    await closed(page)
    await expect(field).toHaveValue('Half a name')
    await expect(field).toBeFocused()

    await openMenu(field)
    await page.keyboard.press('Escape')
    await page.keyboard.press('ControlOrMeta+a')
    await page.keyboard.type('Whole name')
    await expect(field, 'typed while the menu was still fading out').toHaveValue('Whole name')
    await closed(page)

    await pressEdge(page)
    await expect(field, 'without a menu that press closes the dialog').toHaveCount(0)
  })
})

test('the menu works on a one-line field in a sheet, and in a panel over it without closing the panel', async () => {
  await inChat('Text menu sheet', async ({ page, botId }) => {
    await api(page, 'saveRoutine', { botId, name: 'Morning', instruction: 'Report', triggers: [{ type: 'cron', expression: '0 9 * * *', timeZone: 'UTC' }], timeoutSeconds: 3600, enabled: false })
    await openDetails(page, 'Details')
    await page.locator('.routines-card .routine-row').click()
    const editor = page.locator('.routine-editor')
    const title = editor.locator('input.routine-input')
    await openOnMisspelled(title, 'recieve it ')
    await choose(page, 'receive')
    await expect(title).toHaveValue('receive it ')

    await editor.locator('.zone-button').click()
    const search = page.locator('.anchored-panel:not([data-ending-style]) .zone-picker input')
    await copy(page, 'Taipei')
    await openAndChoose(search, 'Paste')
    await expect(search).toHaveValue('Taipei')
    await openMenu(search)
    const { x, y, width } = (await search.boundingBox())!
    await press(page, x + width - 8, y + 12)
    await closed(page)
    await expect(search, 'a press inside the panel closed the menu alone').toBeFocused()
    await openMenu(search)
    await pressEdge(page)
    await closed(page)
    await expect(search, 'and so does one outside the panel').toBeFocused()
    await openMenu(search)
    await escape(page)
    await expect(search).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(search).toHaveCount(0)
    await expect(editor).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(editor).toHaveCount(0)
  })
})

test('Add to dictionary takes the mark off the word', async () => {
  test.skip(process.platform !== 'linux' && !process.env.CI, "macOS and Windows keep the word in this computer's own dictionary")
  await inChat('Text menu dictionary', async ({ page, box }) => {
    // Unlike any word an earlier run added.
    const word = [...String(Date.now())].map((digit) => 'abcdefghij'[Number(digit)]).join('')
    await openOnMisspelled(box, `${word} `)
    await choose(page, 'Add to dictionary')
    await expect(async () => {
      await openMenu(box)
      const marked = await row(page, 'Add to dictionary').isVisible()
      await escape(page)
      expect(marked).toBe(false)
    }).toPass({ timeout: 10_000 })
  })
})

test('the workflow canvas keeps its own right-click menu, beside the one of its search field', async () => {
  const { browser, page } = await attach()
  const ids = async () => (await api<{ workflows: { id: string }[] }>(page, 'workflows', {})).workflows.map((w) => w.id)
  const before = new Set(await ids())
  try {
    await page.locator('.nav-rail [data-page="workflows"]').click()
    const list = page.locator('aside.sidebar')
    if ((await list.evaluate((el) => (el as HTMLElement).offsetWidth)) < 50) await page.getByRole('button', { name: 'Toggle Sidebar', exact: true }).click()
    await page.locator('.sidebar-header').getByRole('button', { name: 'New workflow', exact: true }).click()
    // Until the new workflow has loaded, an empty stand-in of the same class holds the canvas's place.
    const canvas = page.locator('.workflow-viewport:has(.workflow-world)')
    const { width, height } = (await canvas.boundingBox())!
    await canvas.click({ button: 'right', position: { x: width - 80, y: height / 2 } })
    await page.getByRole('menuitem', { name: /^Search/ }).click()
    const search = page.locator('.workflow-search').getByRole('textbox')
    await copy(page, 'approval')
    await openMenu(search)
    await expect(page.getByRole('menu')).toHaveCount(1)
    await choose(page, 'Paste')
    await expect(search).toHaveValue('approval')
    await openMenu(search)
    await escape(page)
    await expect(search, 'Escape closed the menu alone, though its key was let go in the field').toBeFocused()
    await page.keyboard.press('Escape')
    await expect(search, 'without a menu Escape closes the search').toHaveCount(0)
  } finally {
    for (const id of await ids().catch(() => [])) if (!before.has(id)) await api(page, 'deleteWorkflow', { id }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})

test('a right-click in a terminal, whose field only takes its keys, opens no menu', async () => {
  await inChat('Text menu terminal', async ({ page }) => {
    const panel = await openDetails(page, 'Terminal')
    const terminal = panel.locator('.terminal-tab .xterm')
    await expect(terminal).toBeVisible({ timeout: 15_000 })
    await page.evaluate(() => {
      const heard = window as unknown as { textMenus: number }
      heard.textMenus = 0
      window.codync.textMenu.onOpen(() => { heard.textMenus += 1 })
    })
    await terminal.click({ button: 'right', position: { x: 40, y: 12 } })
    await expect.poll(() => page.evaluate(() => (window as unknown as { textMenus: number }).textMenus), 'the window heard of the click').toBe(1)
    await frames(page, 3)
    await expect(page.getByRole('menu')).toHaveCount(0)
  })
})
