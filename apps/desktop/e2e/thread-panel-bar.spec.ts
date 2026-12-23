import { test, expect, type Page } from '@playwright/test'
import { api, attach, holdTask, openPage, setPref, shoot, sidePanel, withPrefs, workBot } from './sandbox.ts'

/** The buttons at the window bar's end, by name, in order. */
const barButtons = (page: Page) => page.locator('.window-bar-end button').evaluateAll((all) => all.map((b) => b.getAttribute('aria-label') ?? b.getAttribute('title')))

test("a thread's panel puts its buttons in the window's bar as a bot's chat does, its tabs row only tabs and +", async ({}, info) => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const name = `Thread bar e2e ${Date.now()}`
  const title = 'Header like the bot'
  const restore = await withPrefs(page, { listHidden: false })
  let botId: string | undefined
  try {
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 1300, height: 760, deviceScaleFactor: 2, mobile: false })
    botId = (await workBot(page, name)).id
    await holdTask(page, botId, title)

    // The bot's chat, panel open: the row the thread's must match.
    await page.locator('.roster-row', { hasText: name }).click()
    await page.getByRole('button', { name: 'Conversation details', exact: true }).click()
    await expect(sidePanel(page)).toBeVisible()
    // Full conversation covers bot history. Threads show their own steps in the transcript.
    const panelButtons = ['Create template', 'Maximize panel', 'Split panel', 'Conversation details']
    await expect.poll(() => barButtons(page)).toEqual(['Full conversation', ...panelButtons])
    await page.screenshot({ path: info.outputPath('bot-panel.png') })

    await openPage(page, 'Threads')
    await page.locator(`[data-thread-row="${title}"]`).click()
    // Closed, only the toggle; the thread's status stays beside its title.
    await expect.poll(() => barButtons(page)).toEqual(['Conversation details'])
    await expect(page.locator('.window-bar-title .window-bar-status')).toContainText('Working')
    await page.getByRole('button', { name: 'Conversation details', exact: true }).click()
    const panel = sidePanel(page)
    await expect(panel).toBeVisible()
    await expect.poll(() => barButtons(page)).toEqual(panelButtons)
    // The tabs row has the tabs and + only.
    const tabs = panel.locator('.panel-tabs').first()
    await expect(tabs.getByRole('button', { name: 'Open a view', exact: true })).toBeVisible()
    for (const gone of ['Create template', 'Split panel', 'Close details']) await expect(tabs.getByRole('button', { name: gone, exact: true })).toHaveCount(0)
    await page.screenshot({ path: info.outputPath('thread-panel.png') })

    // Maximize covers the thread, and puts it back.
    const view = page.locator('.thread-chat')
    await page.getByRole('button', { name: 'Maximize panel', exact: true }).click()
    await expect.poll(async () => (await panel.boundingBox())!.width).toBe((await view.boundingBox())!.width)
    // The covered thread is out of the keyboard's reach.
    await expect(view.locator('.conversation')).toHaveAttribute('inert', '')
    await page.getByRole('button', { name: 'Maximize panel', exact: true }).click()
    await expect.poll(async () => (await panel.boundingBox())!.width).toBeLessThan((await view.boundingBox())!.width)

    // Too narrow for the panel beside it: it covers the thread already, so no Maximize.
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 760, height: 760, deviceScaleFactor: 2, mobile: false })
    await expect.poll(() => barButtons(page)).toEqual(['Create template', 'Split panel', 'Conversation details'])
    await page.screenshot({ path: info.outputPath('thread-panel-narrow.png') })
    await page.getByRole('button', { name: 'Conversation details', exact: true }).click()
    await expect.poll(() => barButtons(page)).toEqual(['Conversation details'])
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await restore()
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})

test("a panel's tabs scroll and reorder independently with + in sight", async ({}, info) => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const name = `Panel tabs e2e ${Date.now()}`
  // Its own title on each run: a try cut short leaves its thread in the list, and the retry clicks by title.
  const title = `Many tabs ${Date.now()}`
  const tabs = ['details', 'library', 'memory', 'computer', 'browser:e2e1', 'settings', 'terminal:e2e1']
  const restore = await withPrefs(page, { listHidden: false, detailsPanelWidth: 400, panelLayout: [{ tabs, shown: 'details' }] })
  let botId: string | undefined
  try {
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 760, deviceScaleFactor: 2, mobile: false })
    botId = (await workBot(page, name)).id
    await holdTask(page, botId, title)
    const check = async (where: string) => {
      const panel = sidePanel(page)
      const row = panel.locator('.panel-tabs-row').first()
      await expect(row.getByRole('tab')).toHaveCount(tabs.length)
      for (const width of [300, 440, 620]) {
        await setPref(page, 'detailsPanelWidth', width)
        await expect.poll(async () => Math.round((await panel.boundingBox())!.width)).toBe(width + 1)
        const box = (await panel.boundingBox())!
        const plus = (await panel.getByRole('button', { name: 'Open a view', exact: true }).first().boundingBox())!
        expect(plus.x + plus.width).toBeLessThanOrEqual(box.x + box.width)
        const widths = await row.locator('.panel-tab').evaluateAll((all) => all.map((t) => t.getBoundingClientRect().width))
        expect(Math.min(...widths)).toBeGreaterThanOrEqual(112)
        // Each as wide as the others.
        expect(Math.max(...widths) - Math.min(...widths)).toBeLessThan(1)
        expect(await row.evaluate((r) => r.scrollWidth > r.clientWidth)).toBe(true)
        await expect(row.locator('.panel-tab.on .panel-tab-close')).toBeVisible()
        await page.screenshot({ path: info.outputPath(`${where}-tabs-${width}.png`) })
      }
    }
    await page.locator('.roster-row', { hasText: name }).click()
    await page.getByRole('button', { name: 'Conversation details', exact: true }).click()
    await check('bot')
    const row = sidePanel(page).locator('.panel-tabs-row').first()
    const box = (await row.boundingBox())!
    const y = box.y + box.height / 2
    const offset = () => row.evaluate((el) => el.scrollLeft)
    const order = () => row.locator('.panel-tab').evaluateAll((els) => els.map((el) => el.getAttribute('data-panel-tab')))
    await page.keyboard.down('Alt')
    await page.mouse.move(box.x + 160, y)
    await page.mouse.down()
    await page.mouse.move(box.x + 30, y, { steps: 5 })
    await page.mouse.up()
    await page.keyboard.up('Alt')
    await expect.poll(offset).toBeGreaterThan(80)
    expect(await order()).toEqual(tabs)
    await page.mouse.wheel(-600, 0)
    await expect.poll(offset).toBe(0)
    await page.mouse.move(box.x + 40, y)
    await page.mouse.down()
    await page.mouse.move(box.x + 200, y, { steps: 5 })
    await expect.poll(order).not.toEqual(tabs)
    await page.keyboard.press('Escape')
    await page.mouse.up()
    await expect.poll(order).toEqual(tabs)
    await page.mouse.move(box.x + 40, y)
    await page.mouse.down()
    await page.mouse.move(box.x + box.width - 3, y, { steps: 10 })
    await expect.poll(order).toEqual([...tabs.slice(1), tabs[0]])
    await page.mouse.up()
    await expect(row.getByRole('tab', { selected: true })).toHaveText('Details')
    await expect(row.getByRole('tab', { selected: true })).toBeInViewport()
    await expect.poll(() => page.evaluate(() => JSON.parse(localStorage.getItem('panelLayout') ?? '[]')[0]?.tabs)).toEqual([...tabs.slice(1), tabs[0]])
    await shoot(row, info.outputPath('sorted.png'))

    await openPage(page, 'Threads')
    await page.locator(`[data-thread-row="${title}"]`).click()
    await page.getByRole('button', { name: 'Conversation details', exact: true }).click()
    await check('thread')
    await expect.poll(order).toEqual([...tabs.slice(1), tabs[0]])
    await page.getByRole('button', { name: 'Split panel', exact: true }).click()
    await expect(sidePanel(page).locator('.panel-tabs-row')).toHaveCount(2)
    await expect.poll(order).toEqual([...tabs.slice(1), tabs[0]])
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await restore()
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})
