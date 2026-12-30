import { test, expect } from '@playwright/test'
import { api, attach, echoBot, holdTask, openPage, rosterRow, setPref, shoot, sidePanel, taskRow, withPrefs, workBot } from './sandbox.ts'

// Browser and Terminal open a new tab each time they are picked; each terminal is its own shell, ended with its tab.
test('picking Browser or Terminal again opens another tab', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  await setPref(page, 'macAccountOnboardingCompleted', true)
  const restore = await withPrefs(page, { listHidden: false, panelLayout: [{ tabs: [], shown: null }] })
  const name = `Multi tabs ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    await page.locator('.roster-row', { hasText: name }).first().click()
    await page.locator('.title-pill').click()
    const panel = page.locator('.side-panel .details-panel')
    const tabs = panel.locator('.panel-tabs-row').first().getByRole('tab')
    const pick = async (view: string) => {
      await panel.getByRole('button', { name: 'Open a view', exact: true }).first().click()
      await panel.locator('.panel-choice', { hasText: view }).click()
    }
    const expectClearEdges = async () => {
      const body = panel.locator('.details-scroll').first()
      for (const edge of ['::before', '::after']) {
        expect(await body.evaluate((el, edge) => getComputedStyle(el, edge).content, edge)).toBe('none')
      }
    }
    await pick('Terminal')
    await expect(panel.locator('.terminal-tab .xterm')).toBeVisible({ timeout: 15_000 })
    // On a busy computer it shows before it has the caret, and the first letters typed were lost.
    await expect(panel.locator('.terminal-tab textarea')).toBeFocused()
    await page.keyboard.type('echo first-shell\n')
    await expect(panel.locator('.terminal-tab')).toContainText('first-shell', { timeout: 15_000 })
    await pick('Terminal')
    await pick('Browser')
    await pick('Browser')
    await expect(tabs).toHaveText(['Terminal', 'Terminal 2', 'Browser', 'Browser 2'])
    await expect(tabs.nth(2).locator('[data-symbol="globe"]')).toBeVisible()
    await expect(tabs.nth(3).locator('[data-symbol="globe"]')).toBeVisible()
    // The second terminal is a shell of its own.
    await tabs.nth(1).click()
    await expect(panel.locator('.terminal-tab .xterm')).toBeVisible({ timeout: 15_000 })
    await expect(panel.locator('.terminal-tab')).not.toContainText('first-shell')
    // The first one is still as it was.
    await tabs.nth(0).click()
    await expect(panel.locator('.terminal-tab')).toContainText('first-shell', { timeout: 15_000 })
    await expectClearEdges()
    // Each browser keeps its own address.
    await tabs.nth(2).click()
    await expectClearEdges()
    const address = panel.getByLabel('Web address')
    await address.focus()
    expect(await address.evaluate((el) => getComputedStyle(el, '::placeholder').maskImage)).toBe('none')
    await address.fill('example.com')
    await address.press('Enter')
    await tabs.nth(3).click()
    await expect(address).toHaveValue('')
    await tabs.nth(2).click()
    await expect(address).toHaveValue('https://example.com/')
    await expectClearEdges()
    // Closing a terminal's tab ends its shell.
    const [, second] = (await page.evaluate(() => JSON.parse(localStorage.getItem('panelLayout') ?? '[]')) as { tabs: string[] }[])[0]!.tabs
    const { term } = await api<{ term: string }>(page, 'botTerminal', { botId, tab: second })
    // A narrow tab (a small window: Windows CI's) shows its close button only while hovered, as a user's pointer does.
    await tabs.nth(1).hover()
    await panel.getByRole('button', { name: 'Close Terminal 2', exact: true }).click()
    await expect(tabs).toHaveText(['Terminal', 'Browser', 'Browser 2'])
    await expect.poll(() => api(page, 'termInput', { term, data: btoa('x') }).then(() => 'open', () => 'gone')).toBe('gone')
  } finally {
    await restore()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// A terminal takes the focus when it is picked, but not from a tab the arrow keys are on.
test('the arrow keys show the tab beside the one in focus, and keep going', async ({}, info) => {
  const { browser, page } = await attach()
  await setPref(page, 'macAccountOnboardingCompleted', true)
  const layout = [{ tabs: ['details', 'computer', 'terminal:keys', 'memory', 'settings'], shown: 'details' }]
  const restore = await withPrefs(page, { listHidden: false, detailsPanelWidth: 400, panelLayout: layout })
  const name = `Arrow tabs ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    await rosterRow(page, name).click()
    // The conversation stays in place while the panel slides in beside it.
    const view = page.locator('.chat-view').first()
    await view.evaluate((el) => el.addEventListener('scroll', () => { el.dataset.scrolled = `${el.scrollLeft}` }))
    await page.locator('.title-pill').click()
    const panel = sidePanel(page)
    const strip = panel.locator('.panel-tabs-row')
    const tab = (title: string) => strip.getByRole('tab', { name: title, exact: true })
    const shows = async (title: string) => {
      const picked = tab(title)
      await expect(picked).toHaveAttribute('aria-selected', 'true')
      await expect(picked).toBeFocused()
      await expect(picked).toBeInViewport({ ratio: 0.9 })
    }
    await tab('Details').click()
    await shows('Details')
    // Nothing scrolled it: not the open tab brought into view, nor Playwright's click on one still sliding in.
    expect(await view.getAttribute('data-scrolled')).toBeNull()
    await page.keyboard.press('ArrowRight')
    await shows('Computer')
    await expect(panel.locator('.computer-tab-header')).toBeVisible()
    await shoot(panel, info.outputPath('computer.png'))
    await page.keyboard.press('ArrowRight')
    await expect(panel.locator('.terminal-tab .xterm')).toBeVisible()
    await shows('Terminal')
    await page.keyboard.press('ArrowRight')
    await shows('Memory')
    await page.keyboard.press('ArrowRight')
    await shows('Settings')
    // Past the end it goes round.
    await page.keyboard.press('ArrowRight')
    await shows('Details')
    await page.keyboard.press('ArrowLeft')
    await shows('Settings')

    // Neither pressing a tab to drag it nor tabbing onto one shows it: only a click or the arrows do.
    await tab('Memory').hover()
    await page.mouse.down()
    await expect(tab('Memory')).toBeFocused()
    await expect(tab('Settings')).toHaveAttribute('aria-selected', 'true')
    await page.mouse.up()
    await shows('Memory')
    // The memory card's own pages follow the arrows too.
    const pages = panel.getByRole('tablist', { name: 'Memory', exact: true }).getByRole('tab')
    await pages.first().click()
    await page.keyboard.press('ArrowRight')
    await expect(pages.nth(1)).toHaveAttribute('aria-selected', 'true')
    await expect(pages.nth(1)).toBeFocused()
    const tabOntoStrip = async () => {
      await panel.getByRole('button', { name: 'Open a view', exact: true }).click()
      await expect(panel.locator('.panel-chooser')).toBeVisible()
      await expect(async () => {
        await page.keyboard.press('Shift+Tab')
        await expect(strip.locator('[role="tab"]:focus')).toHaveCount(1, { timeout: 100 })
      }).toPass()
      await expect(panel.locator('.panel-chooser')).toBeVisible()
    }
    const caret = panel.locator('.terminal-tab textarea')
    await tabOntoStrip()
    // A terminal opened from there by its key, or by Enter on its tab, takes the caret: only the arrows go on past it.
    await page.keyboard.press('t')
    await expect(tab('Terminal 2')).toHaveAttribute('aria-selected', 'true')
    await expect(caret).toBeFocused()
    await tabOntoStrip()
    await expect(tab('Terminal 2')).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(caret).toBeFocused()

    // A click on a terminal's tab still puts the caret in it.
    await tab('Terminal').click()
    await expect(caret).toBeFocused()
  } finally {
    await restore()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// A thread's message box takes the focus when its tab is clicked, but not from a tab the arrow keys are on.
test("the arrow keys go on past a thread's tab, and a click on it still puts the caret in its message box", async () => {
  const { browser, page } = await attach()
  const restore = await withPrefs(page, { listHidden: false, detailsPanelWidth: 400, panelLayout: [{ tabs: ['details', 'memory'], shown: 'details' }] })
  const name = `Arrow thread ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await workBot(page, name)).id
    await holdTask(page, botId, name)
    await rosterRow(page, name).click()
    await page.locator('.title-pill').click()
    const panel = sidePanel(page)
    const tabs = panel.locator('.panel-tabs-row').getByRole('tab')
    await taskRow(panel, name).click()
    const box = panel.locator('.thread-chat .composer-field').getByRole('textbox')
    await expect(box).toBeFocused()
    await expect(tabs).toHaveCount(3)
    await tabs.filter({ hasText: 'Memory' }).click()
    await expect(box).toHaveCount(0)
    // The thread's tab is beside Details, which it was opened from.
    for (const [key, title] of [['Home', 'Details'], ['ArrowRight', name], ['ArrowRight', 'Memory'], ['ArrowLeft', name], ['ArrowLeft', 'Details'], ['End', 'Memory']]) {
      await page.keyboard.press(key)
      const picked = tabs.filter({ hasText: title })
      await expect(picked).toHaveAttribute('aria-selected', 'true')
      if (title === name) await expect(box).toBeVisible()
      await expect(picked).toBeFocused()
    }
    await tabs.filter({ hasText: name }).click()
    await expect(box).toBeFocused()
  } finally {
    await restore()
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})

test("a thread without a bot opens a new terminal each time too", async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  try {
    await openPage(page, 'Threads')
    await page.locator('.sidebar-header').getByRole('button', { name: 'New thread', exact: true }).click()
    const start = page.locator('.new-thread')
    const bots = start.locator('.thread-option[title="Choose a bot"]')
    if (!(await bots.textContent())?.includes('No bot')) {
      await bots.click()
      await page.getByRole('menuitemradio', { name: 'No bot', exact: true }).click()
    }
    await start.getByRole('textbox').fill(`Two shells ${Date.now()}`)
    await start.getByRole('textbox').press('Enter')
    await expect(page.locator('.thread-chat')).toBeVisible({ timeout: 20_000 })
    await page.getByRole('button', { name: 'Conversation details', exact: true }).click()
    const panel = sidePanel(page)
    const tabs = panel.locator('.panel-tabs-row').getByRole('tab')
    for (let i = 0; i < 2; i++) {
      await panel.getByRole('button', { name: 'Open a view', exact: true }).click()
      await panel.locator('.panel-choice', { hasText: 'Terminal' }).click()
    }
    await expect(tabs).toHaveText(['Terminal', 'Terminal 2'])
    await expect(panel.locator('.terminal-tab .xterm')).toBeVisible({ timeout: 15_000 })
    await panel.getByRole('button', { name: 'Close Terminal 2', exact: true }).click()
    await expect(tabs).toHaveText(['Terminal'])
  } finally {
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})
