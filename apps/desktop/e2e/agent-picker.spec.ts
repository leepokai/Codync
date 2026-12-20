import { test, expect } from '@playwright/test'
import { showAgentAs, withoutDefaultLogins } from './app-model.ts'
import { agents, api, appPage, attach, dropLoginProfile, keyedLogin, openDetails, openPage, standInAgent, steerBot } from './sandbox.ts'

test("the bot's settings pick its agent and login in the model panel's rail, each login once", async () => {
  const { browser, page } = await attach()
  const name = `Agent picker e2e ${Date.now()}`
  let botId: string | undefined
  let login: string | undefined
  try {
    // Clients key their agent lists by id, so the host lists each agent once.
    const backends = await agents(page)
    const ids = backends.map((b) => b.id)
    expect(new Set(ids).size, ids.join(', ')).toBe(ids.length)
    expect(backends.filter((b) => b.name === 'Kiro CLI')).toHaveLength(1)
    login = await keyedLogin(page, 'kiro', 'E2E key')

    botId = (await steerBot(page, name, 1)).id
    await page.locator('.roster-row', { hasText: name }).click()
    await openDetails(page, 'Settings')
    const field = page.locator('.details-panel .model-picker-field')
    await field.click()
    const rail = page.locator('.model-picker .model-picker-agent:not(.model-picker-add)')
    await expect(page.locator('.model-picker .model-picker-agent[aria-label^="Kiro CLI"]')).toBeVisible()
    const labels = await rail.evaluateAll((seats) => seats.map((s) => s.getAttribute('aria-label')))
    expect(new Set(labels).size, labels.join(', ')).toBe(labels.length)
    // Only agents with a login to run on: one nobody installed or signed in to has no seat, an API key gives it one.
    const listed = await agents(page)
    const out = listed.filter((b) => b.defaultLogin === false && !b.loginProfiles?.some((p) => p.signedIn))
    expect(out.length, 'the registry lists agents this computer has no login of').toBeGreaterThan(0)
    for (const b of out) expect(labels.filter((l) => l?.startsWith(`${b.name} (not installed)`) || l === b.name || l?.startsWith(`${b.name} · `)), b.id).toEqual([])
    expect(labels.filter((l) => l?.startsWith('Kiro CLI') && l.endsWith('E2E key'))).toHaveLength(1)
    await page.screenshot({ path: 'test-results/agent-picker-logins.png' })

    for (const agent of ['Custom command', 'Kiro CLI']) {
      await page.locator(`.model-picker .model-picker-agent[aria-label^="${agent}"]`).first().click()
      await expect(field).toContainText(agent)
      await expect(page.locator('.model-picker .bot-command')).toHaveCount(agent === 'Custom command' ? 1 : 0)
    }
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (login) await dropLoginProfile(page, login).catch(() => {})
    await browser.close()
  }
})

// #596: an agent whose CLI is there but that can't run yet was called "not installed".
test("an installed agent that can't run says why in the picker, not that it isn't installed", async () => {
  const { browser, page } = await attach()
  const name = `Can't run e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const agent = (await agents(page)).find((b) => b.id === 'pi')!
    botId = (await steerBot(page, name, 1)).id
    await page.locator('.roster-row', { hasText: name }).click()
    await openDetails(page, 'Settings')
    await page.locator('.details-panel .model-picker-field').click()
    const seat = page.locator(`.model-picker .model-picker-agent[aria-label^="${agent.name} ("]`).first()
    const listed = { installed: true, available: false, curated: true, defaultLogin: true, loginProfiles: undefined }
    await showAgentAs(page, agent.id, { ...listed, node: 'missing' })
    await expect(seat).toHaveAttribute('aria-label', `${agent.name} (needs Node.js)`)
    await seat.hover()
    await page.screenshot({ path: 'test-results/agent-picker-needs-node.png' })
    await showAgentAs(page, agent.id, { ...listed, node: null })
    await expect(seat).toHaveAttribute('aria-label', `${agent.name} (can't run yet)`)
    await showAgentAs(page, agent.id, { ...listed, installed: false, node: null })
    await expect(seat).toHaveAttribute('aria-label', `${agent.name} (not installed)`)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.reload() // Back to the agents as this computer has them.
    await browser.close()
  }
})

// A short window (a small laptop, or a window shrunk by hand) still holds the whole panel: its rail and list give up
// height instead of running off the window's edge, where the last agents could be neither seen nor clicked.
test('in a short window the model panel stays inside it, and its last agent can be picked', async () => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const name = `Short picker e2e ${Date.now()}`
  let botId: string | undefined
  let login: string | undefined
  try {
    login = await keyedLogin(page, 'kiro', 'E2E key')
    botId = (await steerBot(page, name, 1)).id
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 1024, height: 560, deviceScaleFactor: 1, mobile: false })
    await page.locator('.roster-row', { hasText: name }).click()
    await openDetails(page, 'Settings')
    await page.locator('.details-panel .model-picker-field').click()
    const panel = page.locator('.model-picker')
    await expect(panel).toBeVisible()
    const [box, height] = [await panel.boundingBox(), await page.evaluate(() => innerHeight)]
    expect(box!.y).toBeGreaterThanOrEqual(0)
    expect(box!.y + box!.height).toBeLessThanOrEqual(height)
    // The bot runs the last seat (Custom command), so another one is picked first.
    await page.locator('.model-picker .model-picker-agent[aria-label^="Kiro CLI"]').first().click()
    const last = page.locator('.model-picker .model-picker-agent:not(.model-picker-add)').last()
    await expect(last).toHaveAttribute('aria-pressed', 'false')
    await last.click()
    await expect(last).toHaveAttribute('aria-pressed', 'true')
    await expect(page.locator('.details-panel .model-picker-field')).toContainText('Custom command')
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (login) await dropLoginProfile(page, login).catch(() => {})
    await browser.close()
  }
})

// The other pickers hold to the same list; Extensions, where a login is added, still has every agent.
test("an agent without a login is in no fallback menu, chat box or new thread, and Extensions lists it", async () => {
  const { browser, page } = await attach()
  const name = `Picker places e2e ${Date.now()}`
  let botId: string | undefined
  let login: string | undefined
  try {
    // One the registry can start without installing it first: + offers only agents that can answer.
    const keyed = (await agents(page)).find((b) => b.available && b.defaultLogin === false && !b.loginProfiles?.length)!
    login = await keyedLogin(page, keyed.id, 'E2E key')
    botId = (await steerBot(page, name, 1)).id
    const out = (await agents(page)).filter((b) => b.defaultLogin === false && !b.loginProfiles?.some((p) => p.signedIn)).map((b) => b.name)
    expect(out.length, 'the registry lists agents this computer has no login of').toBeGreaterThan(0)
    const labels = async (entries: ReturnType<typeof page.locator>) =>
      entries.evaluateAll((all) => all.map((e) => e.getAttribute('aria-label') ?? e.textContent ?? ''))
    const none = (listed: string[]) => expect(listed.filter((l) => out.some((n) => l === n || l.startsWith(`${n} (`) || l.startsWith(`${n} \u00b7`)))).toEqual([])
    const seats = page.locator('.model-picker .model-picker-agent:not(.model-picker-add)')

    await page.locator('.roster-row', { hasText: name }).click()
    await page.locator('.thread-option[title="Model"]').first().click()
    await expect(seats.first()).toBeVisible()
    none(await labels(seats))
    await page.keyboard.press('Escape')

    const panel = await openDetails(page, 'Settings')
    await panel.getByRole('button', { name: 'Add fallback' }).click()
    const menu = page.getByRole('menuitem')
    await expect(menu.filter({ hasText: keyed.name })).toBeVisible()
    none(await labels(menu))
    await page.keyboard.press('Escape')

    await openPage(page, 'Threads')
    await page.locator('aside.sidebar .sidebar-header-action[aria-label="New thread"]').click()
    await page.locator('.new-thread .thread-option[title="Model"]').click()
    await expect(seats.first()).toBeVisible()
    none(await labels(seats))
    await page.keyboard.press('Escape')

    await openPage(page, 'Extensions')
    await page.getByRole('tab', { name: 'Agents' }).click()
    // One that can't run here until something else is installed (fast-agent without uv) has no card there either.
    const cards = (await agents(page)).filter((b) => out.includes(b.name) && (b.available || b.installed || b.curated)).map((b) => b.name)
    expect(cards.length, 'Extensions has agents without a login').toBeGreaterThan(0)
    for (const agent of cards) await expect(appPage(page).locator(`.agent-card[title="${agent}"]`), agent).toHaveCount(1)
  } finally {
    await openPage(page, 'Bots').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (login) await dropLoginProfile(page, login).catch(() => {})
    await browser.close()
  }
})

test('with no default login on the computer, a thread without a bot starts on the API key login there is', async () => {
  const { browser, page } = await attach()
  let login: string | undefined
  try {
    const agent = await standInAgent(page, 'devin')
    login = await keyedLogin(page, agent.id, 'E2E key')
    await withoutDefaultLogins(page)
    await openPage(page, 'Threads')
    await page.locator('aside.sidebar .sidebar-header-action[aria-label="New thread"]').click()
    const start = page.locator('.new-thread')
    const bots = start.locator('.thread-option[title="Choose a bot"]')
    if (!(await bots.textContent())?.includes('No bot')) {
      await bots.click()
      await page.getByRole('menuitemradio', { name: 'No bot', exact: true }).click()
    }
    await expect(start).toContainText(`New thread with ${agent.name}`)
    await start.locator('.thread-option[title="Model"]').click()
    await expect(page.locator('.model-picker .model-picker-agent[aria-pressed="true"]')).toHaveAttribute('aria-label', `${agent.name} · E2E key`)
    await page.keyboard.press('Escape')
    await start.getByRole('textbox').fill(`Keyed start e2e ${Date.now()}`)
    await start.getByRole('textbox').press('Enter')
    // What the host started it on.
    const started = async () => (await api<{ setup: { backend?: string; loginProfile?: string | null } | null }>(page, 'lastPlainThread', {})).setup
    await expect.poll(started, { timeout: 20_000 }).toMatchObject({ backend: agent.id, loginProfile: login })
  } finally {
    await openPage(page, 'Bots').catch(() => {})
    if (login) await dropLoginProfile(page, login).catch(() => {})
    await page.reload() // Back to the logins this computer has.
    await browser.close()
  }
})
