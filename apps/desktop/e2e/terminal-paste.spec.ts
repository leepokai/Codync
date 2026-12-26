import { test, expect, type Locator, type Page } from '@playwright/test'
import { addAccount, animationsDone, api, attach, dropLoginProfile, echoBot, loginProfileRow, NO_STAND_INS, openDetails, rosterRow, standInAgent, useEnglish } from './sandbox.ts'

// Pasting into a terminal (lib/terminal-paste.ts, issue #1634): a sign-in asks for a code copied in the browser, and
// xterm.js sent Ctrl+V on to the program as a control character.

useEnglish()

const copy = (page: Page, text: string) => page.evaluate((text) => window.codync.app.copy(text), text)
const menuRow = (page: Page, name: string) => page.locator('.text-menu:not([data-ending-style])').getByRole('menuitem', { name, exact: true })

async function pick(terminal: Locator, name: string) {
  const page = terminal.page()
  await terminal.click({ button: 'right', position: { x: 40, y: 12 } })
  await menuRow(page, name).click()
  await expect(page.locator('.text-menu')).toHaveCount(0)
}

/** The middle of `text` where the terminal drew it. */
const placeOf = (terminal: Locator, text: string) => terminal.locator('.xterm-rows').evaluate((rows, text) => {
  const walker = document.createTreeWalker(rows, NodeFilter.SHOW_TEXT)
  while (walker.nextNode()) {
    const at = walker.currentNode.textContent?.indexOf(text) ?? -1
    if (at < 0) continue
    const range = document.createRange()
    range.setStart(walker.currentNode, at)
    range.setEnd(walker.currentNode, at + text.length)
    const { x, y, width, height } = range.getBoundingClientRect()
    return { x: x + width / 2, y: y + height / 2 }
  }
  throw new Error(`The terminal doesn't show ${text}`)
}, text)

test('a code copied elsewhere pastes into a sign-in terminal, by its key and by right-click', async () => {
  test.skip(process.platform === 'win32', NO_STAND_INS)
  const { browser, page } = await attach()
  let profile: string | undefined
  try {
    profile = await addAccount(page, await standInAgent(page, 'devin'), (id) => (profile = id))
    await loginProfileRow(page, profile).getByRole('button', { name: 'Sign in' }).click()
    const terminal = page.locator('.setup-terminal-surface')
    await expect(terminal).toContainText('press Enter to sign in')
    await animationsDone(page.locator('.modal-content'))
    await expect(terminal.locator('.xterm-helper-textarea')).toBeFocused()

    await copy(page, 'by-key#1')
    await page.keyboard.press('ControlOrMeta+v')
    await expect(terminal).toContainText('by-key#1')
    await copy(page, 'by-menu#2')
    await pick(terminal, 'Paste')
    await expect(terminal, 'typed once each, in the order they were pasted').toContainText('by-key#1by-menu#2')
    await page.screenshot({ path: test.info().outputPath('sign-in-pasted.png') })
    await page.keyboard.press('Enter')
    await expect(terminal).toContainText('Signed in.')
  } finally {
    if (profile) await dropLoginProfile(page, profile)
    await browser.close()
  }
})

test("a shell's right-click menu pastes into it and copies what is selected in it", async () => {
  const { browser, page } = await attach()
  const name = `Terminal paste e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    await rosterRow(page, name).click()
    const terminal = (await openDetails(page, 'Terminal')).locator('.terminal-tab .xterm')
    await expect(terminal).toBeVisible({ timeout: 15_000 })
    // A shell still starting may clear what came before its prompt.
    await expect(terminal.locator('.xterm-rows')).toHaveText(/\S/)
    await copy(page, 'echo pasted-in')
    await terminal.click({ button: 'right', position: { x: 40, y: 12 } })
    await expect(menuRow(page, 'Paste')).toBeEnabled()
    await page.screenshot({ path: test.info().outputPath('terminal-menu.png') })
    await menuRow(page, 'Paste').click()
    await expect(page.locator('.text-menu')).toHaveCount(0)
    await expect(terminal).toContainText('echo pasted-in')
    if (process.platform === 'win32') {
      await copy(page, '-by-key')
      await page.keyboard.press('Control+v')
      await expect(terminal).toContainText('echo pasted-in-by-key')
    }

    const word = await placeOf(terminal, 'pasted-in')
    await page.mouse.dblclick(word.x, word.y)
    await page.mouse.click(word.x, word.y, { button: 'right' })
    await menuRow(page, 'Copy').click()
    await expect(page.locator('.text-menu')).toHaveCount(0)
    await pick(terminal, 'Paste')
    await expect(terminal, 'Copy put the word on the clipboard').toContainText(/(pasted-in\S*)\1/)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
