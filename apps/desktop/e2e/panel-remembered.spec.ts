import { test, expect, type Locator, type Page } from '@playwright/test'
import { animationsDone, api, attach, echoBot, holdTask, openPage, planUnavailable, rosterRow, setViewport, sidePanel, withPrefs, workBot } from './sandbox.ts'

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

test('a reply under a maximized panel stays unread on coming back, until the conversation shows', async () => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const restore = await withPrefs(page, { listHidden: false, detailsPanelWidth: 400, panelLayout: [{ tabs: ['details'], shown: 'details' }] })
  const [a, b] = ['A', 'B'].map((n) => `Unread ${n} ${Date.now()}`) as [string, string]
  const ids: string[] = []
  const dot = () => rosterRow(page, a).locator('[data-dot="unread"]')
  try {
    await setViewport(cdp, 1300, 800)
    // Only a focused window reads.
    await cdp.send('Emulation.setFocusEmulationEnabled', { enabled: true })
    for (const name of [a, b]) ids.push((await echoBot(page, name)).id)
    await openPage(page, 'Bots')
    await show(page, a)
    await toggle(page).click()
    await maximize(page).click()
    await show(page, b)
    await api(page, 'send', { botId: ids[0], text: 'hello' })
    await expect(dot()).toBeVisible({ timeout: 20_000 })
    await show(page, a)
    await expect(conversation(page)).toHaveAttribute('inert', '')
    // eslint-disable-next-line no-restricted-syntax -- checks that the host does NOT hear it was read within a time
    await page.waitForTimeout(1500)
    await expect(dot()).toBeVisible()
    await maximize(page).click()
    await expect(dot()).toHaveCount(0)
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await restore()
    for (const botId of ids) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("a thread without a bot keeps its panel's tabs but its terminals, and a thread shown as a tab has no panel of its own", async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const name = `Panel tabs kept ${Date.now()}`
  const plain = `Plain ${name}`
  const restore = await withPrefs(page, { listHidden: false, detailsPanelWidth: 400, panelLayout: [{ tabs: ['details'], shown: 'details' }] })
  let botId: string | undefined
  let started: { botId: string; taskId: string } | undefined
  const thread = async (title: string) => {
    await animationsDone(page.locator('[data-thread-row]'))
    await page.locator(`[data-thread-row="${title}"]`).click()
    await expect(page.locator('.window-bar-title')).toContainText(title)
  }
  try {
    await setViewport(cdp, 1300, 800)
    botId = (await workBot(page, name)).id
    await holdTask(page, botId, name)
    started = await api<{ botId: string; taskId: string }>(page, 'startThread', { text: plain, setup: { backend: 'devin' } })
    await openPage(page, 'Threads')
    await thread(plain)
    await toggle(page).click()
    for (const view of ['Browser', 'Terminal']) {
      await sidePanel(page).getByRole('button', { name: 'Open a view', exact: true }).click()
      await sidePanel(page).locator('.panel-choice', { hasText: view }).click()
    }
    await expect(sidePanel(page).getByRole('tab')).toHaveText(['Browser', 'Terminal'])
    await thread(name)
    await toggle(page).click()
    await maximize(page).click()
    await thread(plain)
    await expect(sidePanel(page).getByRole('tab')).toHaveText(['Browser'])

    // The other thread, left maximized on the Threads page, as a tab of its bot's panel: only its conversation.
    await openPage(page, 'Bots')
    await show(page, name)
    await toggle(page).click()
    await sidePanel(page).locator('.work-row', { hasText: name }).first().click()
    const tab = sidePanel(page).first().locator('.thread-chat')
    await expect(tab.locator('.conversation')).toBeVisible()
    await expect(tab.locator('.conversation')).not.toHaveAttribute('inert', '')
    await expect(tab.locator('.side-panel')).toHaveCount(0)
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await restore()
    for (const id of [botId, started?.botId]) if (id) await api(page, 'stopWork', { botId: id }).catch(() => {})
    if (started) await api(page, 'dropWork', started).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})

test("a plan thread's panel opens on its plan once, and stays closed once the user closed it", async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const name = `Panel plan ${Date.now()}`
  const topic = `Topic ${Date.now()} PLAN:save`
  const restore = await withPrefs(page, { listHidden: false, detailsPanelWidth: 400, panelLayout: [{ tabs: ['details'], shown: 'details' }] })
  let botId: string | undefined
  const thread = async (title: string) => {
    await animationsDone(page.locator('[data-thread-row]'))
    await page.locator(`[data-thread-row="${title}"]`).click()
    await expect(page.locator('.window-bar-title')).toContainText(title)
  }
  try {
    await setViewport(cdp, 1300, 800)
    botId = (await workBot(page, name)).id
    test.skip(!!(await planUnavailable(page, botId)), 'no plan mode on this computer (its OS sandbox cannot hold a plan)')
    await holdTask(page, botId, name)
    await api(page, 'send', { botId, text: `/plan ${topic}`, clientNonce: `panel-plan-${Date.now()}` })
    await expect.poll(async () => (await api<{ bot: { work: { title: string; planDoc?: object }[] } }>(page, 'updateBot', { id: botId })).bot.work.some((t) => t.title === topic && t.planDoc), { timeout: 20_000 }).toBe(true)
    await openPage(page, 'Threads')
    await thread(topic)
    await expect(sidePanel(page).locator('.plan-panel')).toBeVisible()
    await thread(name)
    await thread(topic)
    await expect(sidePanel(page).locator('.plan-panel')).toBeVisible()
    await toggle(page).click()
    await expect(sidePanel(page)).toHaveCount(0)
    await thread(name)
    await thread(topic)
    await expect(page.getByRole('button', { name: 'Plan', exact: true })).toBeVisible()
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
