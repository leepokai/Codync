import { test, expect, type Locator, type Page } from '@playwright/test'
import { animationsDone, api, attach, holdTask, openPage, rosterRow, setViewport, sidePanel, withPrefs, workBot } from './sandbox.ts'

// Each conversation keeps its side panel as it was left (open or closed, maximized or not) while the app runs.

const toggle = (page: Page) => page.getByRole('button', { name: 'Conversation details', exact: true })
const maximize = (page: Page) => page.getByRole('button', { name: 'Maximize panel', exact: true })
const conversation = (page: Page) => page.locator('.detail:not([hidden]) .chat-view > .conversation').first()

/** The chat shown is `name`'s: its title is in the window's bar. */
async function show(page: Page, name: string) {
  await rosterRow(page, name).click()
  await expect(page.locator('.window-bar-title')).toContainText(name)
}

/** Clicks `row` and notes, for every frame of the next 500 ms, how far from the window's edge the panel sits and the
 * least opacity of what fades in inside it: [0, 1] only, when the panel comes back without sliding or fading. */
const framesOf = (row: Locator) => row.evaluate(async (el: HTMLElement) => {
  el.click()
  const seen = new Set<string>()
  for (const end = performance.now() + 500; performance.now() < end;) {
    await new Promise(requestAnimationFrame)
    const panel = document.querySelector<HTMLElement>('.detail:not([hidden]) .side-panel')
    if (!panel) seen.add('none')
    else seen.add(`${getComputedStyle(panel).right} ${Math.min(1, ...[...panel.querySelectorAll('.fade-in')].map((f) => Number(getComputedStyle(f).opacity)))}`)
  }
  return [...seen]
})

test('each bot keeps its panel as it was left: open, maximized or closed', async ({}, info) => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const restore = await withPrefs(page, { listHidden: false, detailsPanelWidth: 400, panelLayout: [{ tabs: ['details'], shown: 'details' }] })
  const [a, b] = ['A', 'B'].map((n) => `Panel ${n} ${Date.now()}`) as [string, string]
  const ids: string[] = []
  try {
    await setViewport(cdp, 1300, 800)
    for (const name of [a, b]) ids.push((await workBot(page, name)).id)
    await openPage(page, 'Bots')
    await show(page, a)
    await expect(sidePanel(page)).toHaveCount(0)
    await toggle(page).click()
    await expect(sidePanel(page)).toBeVisible()
    await page.screenshot({ path: info.outputPath('1-a-open.png') })

    // B was never opened: closed, as before.
    await show(page, b)
    await expect(sidePanel(page)).toHaveCount(0)
    await page.screenshot({ path: info.outputPath('2-b-closed.png') })

    // Back on A it is there at once, without sliding or fading in again; B is still closed.
    expect((await framesOf(rosterRow(page, a))).filter((f) => f !== 'none')).toEqual(['0px 1'])
    await expect(sidePanel(page)).toBeVisible()
    await page.screenshot({ path: info.outputPath('3-a-still-open.png') })
    await show(page, b)
    await expect(sidePanel(page)).toHaveCount(0)

    // Maximized is kept too, and A's conversation under it stays out of reach.
    await show(page, a)
    await maximize(page).click()
    await expect(conversation(page)).toHaveAttribute('inert', '')
    await show(page, b)
    await expect(conversation(page)).not.toHaveAttribute('inert', '')
    await show(page, a)
    await expect(conversation(page)).toHaveAttribute('inert', '')
    await page.screenshot({ path: info.outputPath('4-a-still-maximized.png') })
    await maximize(page).click()

    // Closed by the user, it stays closed.
    await toggle(page).click()
    await expect(sidePanel(page)).toHaveCount(0)
    await show(page, b)
    await show(page, a)
    await expect(sidePanel(page)).toHaveCount(0)
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await restore()
    for (const botId of ids) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('in a window too narrow for both, coming back shows the conversation, and the panel again once there is room', async ({}, info) => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const restore = await withPrefs(page, { listHidden: false, sidebarWidth: 240, detailsPanelWidth: 400, panelLayout: [{ tabs: ['details'], shown: 'details' }] })
  const [a, b] = ['A', 'B'].map((n) => `Narrow ${n} ${Date.now()}`) as [string, string]
  const ids: string[] = []
  try {
    await setViewport(cdp, 1300, 800)
    for (const name of [a, b]) ids.push((await workBot(page, name)).id)
    await openPage(page, 'Bots')
    await show(page, a)
    await toggle(page).click()
    await expect(sidePanel(page)).toBeVisible()
    await show(page, b)

    await setViewport(cdp, 760, 700)
    // Never over the conversation on the way, not even for a frame.
    expect(await framesOf(rosterRow(page, a))).toEqual(['none'])
    await expect(page.locator('.window-bar-title')).toContainText(a)
    await expect(conversation(page)).not.toHaveAttribute('inert', '')
    await page.screenshot({ path: info.outputPath('narrow-conversation-first.png') })
    // One press opens it over the conversation, one closes it.
    await toggle(page).click()
    await expect(sidePanel(page)).toBeVisible()
    await expect(conversation(page)).toHaveAttribute('inert', '')

    // The same window, left with the panel over A: still the conversation first.
    await show(page, b)
    await show(page, a)
    await expect(conversation(page)).not.toHaveAttribute('inert', '')
    await expect(sidePanel(page)).toHaveCount(0)

    // With room again it is back beside the conversation.
    await show(page, b)
    await setViewport(cdp, 1300, 800)
    await show(page, a)
    await expect(sidePanel(page)).toBeVisible()
    await expect(conversation(page)).not.toHaveAttribute('inert', '')
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await restore()
    for (const botId of ids) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("each thread keeps its panel as it was left, apart from its bot's chat", async ({}, info) => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const restore = await withPrefs(page, { listHidden: false, detailsPanelWidth: 400, panelLayout: [{ tabs: ['details'], shown: 'details' }] })
  const name = `Panel threads ${Date.now()}`
  let botId: string | undefined
  const thread = async (title: string) => {
    await animationsDone(page.locator('[data-thread-row]'))
    await page.locator(`[data-thread-row="${title}"]`).click()
    await expect(page.locator('.window-bar-title')).toContainText(title)
  }
  const [one, two] = [`First ${name}`, `Second ${name}`]
  try {
    await setViewport(cdp, 1300, 800)
    botId = (await workBot(page, name)).id
    await holdTask(page, botId, one)
    await holdTask(page, botId, two)
    await openPage(page, 'Bots')
    await show(page, name)
    await openPage(page, 'Threads')
    await thread(one)
    await toggle(page).click()
    await maximize(page).click()
    await expect(conversation(page)).toHaveAttribute('inert', '')
    await thread(two)
    await expect(sidePanel(page)).toHaveCount(0)
    await thread(one)
    await expect(sidePanel(page)).toBeVisible()
    await expect(conversation(page)).toHaveAttribute('inert', '')
    await page.screenshot({ path: info.outputPath('thread-still-maximized.png') })

    // Through another page too; the bot's own chat never had its panel open.
    await openPage(page, 'Bots')
    await expect(sidePanel(page)).toHaveCount(0)
    await openPage(page, 'Threads')
    await thread(one)
    await expect(sidePanel(page)).toBeVisible()
    await toggle(page).click()
    await thread(two)
    await thread(one)
    await expect(sidePanel(page)).toHaveCount(0)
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
